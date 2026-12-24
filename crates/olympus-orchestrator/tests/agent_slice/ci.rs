//! The fake CI: it concludes a dispatched run once the `ci` step that asked for it waits, and
//! keeps `github.json` current with what the fake GitHub was asked.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use olympus_testkit::github::{Dispatch, FakeGithub};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{Dirs, GITHUB_FILE, REPOSITORY};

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

/// Whether the `ci` step behind the dispatch was deferred with `ci_pending`. The title of the
/// run is `olympus <run>:ci:<iteration>:ci:<head>`.
async fn deferred(admin: &PgPool, dispatch: &Dispatch) -> bool {
    let title = dispatch.display_title.strip_prefix("olympus ");
    let mut parts = title.unwrap_or_default().split(':');
    let (run, iteration) = (parts.next(), parts.nth(1));
    let (Some(run), Some(iteration)) = (run, iteration) else {
        panic!("not a CI run of Olympus: {}", dispatch.display_title);
    };
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.execution_history h \
         JOIN olympus.step s ON s.id = h.step_id \
         WHERE h.run_id::text = $1 AND s.node_key = 'ci' AND s.iteration::text = $2 \
         AND h.event_name = 'workflow.step.deferred' AND h.cause = 'ci_pending')",
    )
    .bind(run)
    .bind(iteration)
    .fetch_one(admin)
    .await
    .expect("read the deferrals of ci")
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
    loop {
        for dispatch in github.dispatches() {
            if done.contains(&dispatch.run_id) {
                continue;
            }
            let first = *seen.entry(dispatch.run_id).or_insert_with(Instant::now);
            if deferred(admin, &dispatch).await {
                let checks = [("completed", Some("success"))];
                github.set_check_runs(REPOSITORY, &dispatch.head_sha, &checks);
                github.complete_run(REPOSITORY, dispatch.run_id, "success");
                done.insert(dispatch.run_id);
            } else {
                assert!(
                    first.elapsed() < DEFERRAL_DEADLINE,
                    "ci was not deferred within {DEFERRAL_DEADLINE:?} of {}",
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
