//! The fake CI and candidate build: it concludes a dispatched run once the step that asked for
//! it waits, records the build evidence of a candidate build as the producer would, and keeps
//! `github.json` current with what the fake GitHub was asked.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use olympus_app::{
    release::{NewEvidence, ProducerIdentity, ReleaseEvidence},
    worktrees::mirror::RepositoryMirror,
};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
    release::EvidenceKind,
};
use olympus_integrations::mirror::GitMirror;
use olympus_platform::clock::SystemClock;
use olympus_postgres::release::PgReleaseEvidence;
use olympus_testkit::github::{Dispatch, FakeGithub};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::{
    BUILD_WORKFLOW, Dirs, GITHUB_FILE, IMAGE, PROJECT_SLUG, REPOSITORY, TARGET,
    world::worktree_settings,
};

const POLL: Duration = Duration::from_millis(200);
/// How long a dispatched run may go without the deferral of its `ci` step.
const DEFERRAL_DEADLINE: Duration = Duration::from_secs(60);

/// Replaces `github.json` in one step, so that a reader never sees half of it.
pub(super) fn keep(github: &FakeGithub, work: &Path) -> std::io::Result<()> {
    let calls: Vec<Value> = github
        .calls()
        .iter()
        .map(|call| {
            json!({
                "endpoint": format!("{:?}", call.endpoint),
                "repository": call.repository,
                "status": call.status,
            })
        })
        .collect();
    let dispatches: Vec<Value> = github
        .dispatches()
        .iter()
        .map(|dispatch| {
            json!({
                "workflow": dispatch.workflow,
                "git_ref": dispatch.git_ref,
                "run_id": dispatch.run_id,
                "head_sha": dispatch.head_sha,
            })
        })
        .collect();
    let state = json!({
        "calls": calls,
        "pull_requests": github.pull_requests(REPOSITORY),
        "dispatches": dispatches,
        "main": github.branch_tip(REPOSITORY, "main"),
    });
    let next = work.join("github.json.next");
    std::fs::write(&next, state.to_string())?;
    std::fs::rename(next, work.join(GITHUB_FILE))
}

/// The run, the node and the iteration of a dispatch. Its title is
/// `olympus <run>:<node>:<iteration>:ci:<sha>`.
fn asked_by(dispatch: &Dispatch) -> (Uuid, &str, &str) {
    let title = dispatch.display_title.strip_prefix("olympus ");
    let mut parts = title.unwrap_or_default().split(':');
    let run = parts.next().and_then(|run| run.parse().ok());
    let (Some(run), Some(node @ ("ci" | "candidate")), Some(iteration)) =
        (run, parts.next(), parts.next())
    else {
        panic!("not a run of Olympus: {}", dispatch.display_title);
    };
    (run, node, iteration)
}

/// Whether the step behind the dispatch was deferred with its wait.
async fn deferred(admin: &PgPool, dispatch: &Dispatch) -> bool {
    let (run, node, iteration) = asked_by(dispatch);
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.execution_history h \
         JOIN olympus.step s ON s.id = h.step_id \
         WHERE h.run_id = $1 AND s.node_key = $2 AND s.iteration::text = $3 \
         AND h.event_name = 'workflow.step.deferred' AND h.cause = $2 || '_pending')",
    )
    .bind(run)
    .bind(node)
    .bind(iteration)
    .fetch_one(admin)
    .await
    .expect("read the deferrals")
}

/// What the candidate build workflow records of the commit it built.
async fn record_build(admin: &PgPool, run: Uuid, source_sha: &str) {
    let project: Uuid = sqlx::query_scalar("SELECT project_id FROM olympus.run WHERE id = $1")
        .bind(run)
        .fetch_one(admin)
        .await
        .expect("read the run");
    // The first candidate of a world keeps the fixed digest of the tests; a later run builds
    // another image, so that its release is not the one already live.
    let later: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.release_candidate WHERE run_id <> $1)",
    )
    .bind(run)
    .fetch_one(admin)
    .await
    .expect("read the candidates");
    let digest = if later {
        format!("{0}{0}", run.simple())
    } else {
        "1".repeat(64)
    };
    let evidence = NewEvidence {
        project: ProjectId(project),
        run: RunId(run),
        target: TARGET.to_owned(),
        kind: EvidenceKind::Build,
        source_sha: source_sha.to_owned(),
        image_digest: format!("sha256:{digest}"),
        producer: ProducerIdentity {
            repository: REPOSITORY.to_owned(),
            workflow: BUILD_WORKFLOW.to_owned(),
            git_ref: "refs/heads/main".to_owned(),
            run_id: "42".to_owned(),
            run_attempt: 1,
        },
        result: json!({"image": IMAGE}),
        observed_at: SystemClock.now(),
    };
    PgReleaseEvidence::new(admin.clone(), Arc::new(SystemClock))
        .record_evidence(evidence)
        .await
        .expect("record the build evidence");
}

/// Removes `github.json` when dropped. A file that no completer keeps current is stale and
/// would let a report count too little, so without one every report fails.
struct Kept(PathBuf);

impl Drop for Kept {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.0) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::error!(%error, "cannot remove the stale github.json");
            }
            _ => {}
        }
    }
}

/// Runs until the world is dropped. A failure ends it with a panic, which the panic hook
/// prints. `github.json` is removed however it ends.
pub(super) fn complete_ci(
    github: Arc<FakeGithub>,
    admin: PgPool,
    dirs: Dirs,
) -> impl Future<Output = ()> {
    let kept = Kept(dirs.work.join(GITHUB_FILE));
    async move {
        let _kept = kept;
        conclude(&github, &admin, &dirs).await;
    }
}

async fn conclude(github: &FakeGithub, admin: &PgPool, dirs: &Dirs) {
    let mut seen = BTreeMap::new();
    let mut done = BTreeSet::new();
    let mirror = GitMirror::new(&worktree_settings(dirs));
    let remote = github.repo_dir(REPOSITORY);
    let mut main = github.branch_tip(REPOSITORY, "main");
    loop {
        // A merge moves `main`; without the refresh the next run starts from the old head and
        // its merge is refused with `base_moved`.
        let tip = github.branch_tip(REPOSITORY, "main");
        if tip != main {
            if let Err(error) = mirror.fetch(PROJECT_SLUG, &remote.to_string_lossy()).await {
                panic!("cannot refresh the mirror: {error}");
            }
            main = tip;
        }
        for dispatch in github.dispatches() {
            if done.contains(&dispatch.run_id) {
                continue;
            }
            let first = *seen.entry(dispatch.run_id).or_insert_with(Instant::now);
            if deferred(admin, &dispatch).await {
                let (run, node, _) = asked_by(&dispatch);
                if node == "candidate" {
                    record_build(admin, run, &dispatch.inputs["source_sha"]).await;
                }
                let checks = [("completed", Some("success"))];
                github.set_check_runs(REPOSITORY, &dispatch.head_sha, &checks);
                github.complete_run(REPOSITORY, dispatch.run_id, "success");
                done.insert(dispatch.run_id);
            } else {
                assert!(
                    first.elapsed() < DEFERRAL_DEADLINE,
                    "the step was not deferred within {DEFERRAL_DEADLINE:?} of {}",
                    dispatch.display_title
                );
            }
        }
        if let Err(error) = keep(github, &dirs.work) {
            panic!("cannot keep {GITHUB_FILE}: {error}");
        }
        tokio::time::sleep(POLL).await;
    }
}
