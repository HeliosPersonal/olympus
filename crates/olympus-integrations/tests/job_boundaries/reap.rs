//! The reaper: Jobs without a live attempt and worktrees of finished runs.

use std::{path::PathBuf, sync::Arc};

use olympus_app::{
    agent_jobs::{
        JobReaper,
        ports::{JobCluster, JobLedger},
    },
    execution::{Claim, WorkQueue},
    worktrees::{
        mirror::RepositoryMirror,
        ports::WorktreeRepository,
        roles::{RoleWorktreeSpec, RoleWorktrees},
    },
};
use olympus_domain::{
    agent_contract::AdapterFailure,
    agent_jobs::AttemptOutcome,
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::roles::Role,
};
use olympus_integrations::{
    mirror::GitMirror, settings::WorktreeSettings, worktrees::GitWorktrees,
};
use olympus_postgres::workflow::role_branch::PgRoleBranches;
use olympus_testkit::{
    fixtures::insert_ready_steps,
    git::{GitDir, temp_git_repo},
};
use serde_json::json;
use tempfile::TempDir;

use crate::support::{World, actor, claim_step, held, job_spec, request, start, submitted};

const ORPHAN: &str = "olympus-agent-ffffffffffffffffffffffffffffffff";
const UNMANAGED: &str = "somebody-elses-job";

/// Two role worktrees of the first run, the Job of an abandoned attempt and of a live one, a
/// managed Job without a row and a Job of somebody else.
struct Orphans {
    world: World,
    trees: Arc<RoleWorktrees>,
    git: Arc<GitWorktrees>,
    root: PathBuf,
    abandoned: String,
    live: String,
    _scratch: TempDir,
    _source: GitDir,
}

impl Orphans {
    async fn new() -> Self {
        let (world, grants) = World::ready().await;
        let abandoned = submit(&world, &world.claims[0][0], grants[0]).await;
        let live = submit(&world, &world.claims[1][0], grants[1]).await;
        let managed = json!({"app.kubernetes.io/managed-by": "olympus"});
        world.cluster.put_job(ORPHAN, &managed);
        world.cluster.put_job(UNMANAGED, &json!({"app": "other"}));

        // Only the live attempt gets a heartbeat before the leases end.
        world.advance(20);
        let claim = &world.claims[1][0];
        let claim = ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        };
        world
            .execution()
            .heartbeat(&claim, &ClaimConfig::default())
            .await
            .expect("heartbeat");
        world.advance(11);
        world.reclaim().await;

        let scratch = TempDir::new().expect("scratch directory");
        let files = scratch.path().join("files");
        std::fs::create_dir_all(&files).expect("files");
        std::fs::write(files.join("README.md"), "fixture\n").expect("a source file");
        let (source, base) = temp_git_repo(&files);
        let settings = WorktreeSettings {
            repo_cache: scratch.path().join("cache"),
            worktree_root: scratch.path().join("worktrees"),
            bundle_max_bytes: 200 << 20,
        };
        std::fs::create_dir_all(&settings.repo_cache).expect("cache");
        std::fs::create_dir_all(settings.worktree_root.join("notes")).expect("another directory");
        let claim = &world.claims[0][0];
        let slug: String = sqlx::query_scalar("SELECT slug FROM olympus.project WHERE id = $1")
            .bind(claim.project_id.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the slug");
        sqlx::query("UPDATE olympus.run SET source_revision = $1 WHERE id = $2")
            .bind(&base)
            .bind(claim.run_id.as_uuid())
            .execute(&world.db.admin)
            .await
            .expect("pin the revision");
        let origin = source.path.parent().expect("a work tree").to_string_lossy();
        GitMirror::new(&settings)
            .fetch(&slug, &origin)
            .await
            .expect("fetch the mirror");
        let git = Arc::new(GitWorktrees::new(&settings));
        let ledger = PgRoleBranches::new(world.db.app.clone(), world.clock.clone());
        let trees = Arc::new(RoleWorktrees::new(Arc::new(ledger), git.clone()));
        for role in [Role::Developer, Role::Qa] {
            let spec = RoleWorktreeSpec {
                project_id: claim.project_id,
                run_id: claim.run_id,
                role,
                base_revision: base.clone(),
            };
            trees
                .create(&actor(), &spec)
                .await
                .expect("create a worktree");
        }
        Self {
            world,
            trees,
            git,
            root: settings.worktree_root,
            abandoned,
            live,
            _scratch: scratch,
            _source: source,
        }
    }

    fn reaper(&self) -> JobReaper {
        let ledger: Arc<dyn JobLedger> = self.world.ledger();
        let cluster: Arc<dyn JobCluster> = self.world.client();
        let git: Arc<dyn WorktreeRepository> = self.git.clone();
        JobReaper::new(ledger, cluster, self.world.clock.clone(), actor())
            .with_worktrees(self.trees.clone(), git)
    }

    async fn end_the_run(&self) {
        sqlx::query("UPDATE olympus.run SET status = 'failed', finished_at = $1 WHERE id = $2")
            .bind(olympus_domain::clock::Clock::now(self.world.clock.as_ref()))
            .bind(self.world.claims[0][0].run_id.as_uuid())
            .execute(&self.world.db.admin)
            .await
            .expect("end the run");
    }

    /// The names in the worktree root.
    fn directories(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.root)
            .expect("read the root")
            .map(|entry| entry.expect("an entry").file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

/// Creates the Job of a claim as a runner that then dies.
async fn submit(world: &World, claim: &Claim, grant: uuid::Uuid) -> String {
    let envelope = world.envelope(claim);
    let ledger = world.ledger();
    let request = request(claim, grant, &envelope);
    let reserved = ledger.reserve(&actor(), &request, "olympus-agents").await;
    let row = held(reserved.expect("reserve"));
    let now = olympus_domain::clock::Clock::now(world.clock.as_ref());
    let spec = job_spec(&row, claim, &envelope, now);
    world.client().create(&spec).await.expect("create the Job");
    submitted(&world.cluster, claim).await
}

#[tokio::test]
async fn reaper_removes_only_orphans() {
    let orphans = Orphans::new().await;
    let world = &orphans.world;
    let reaper = orphans.reaper();
    let run = world.claims[0][0].run_id;
    let trees = [format!("{run}-developer"), format!("{run}-qa")];
    let mut with_notes = trees.to_vec();
    with_notes.push("notes".to_owned());
    assert_eq!(orphans.directories(), with_notes);
    assert_eq!(orphans.git.run_ids().await.expect("run ids"), [run]);

    world.cluster.linger(1);
    let report = reaper.pass().await;
    assert_eq!(report.failures, 0);
    assert_eq!(report.jobs_deleted, 2);
    assert_eq!(report.jobs_closed, 0, "the Job was still there");
    assert_eq!(report.worktrees_removed, 0, "the run is running");
    let report = reaper.pass().await;
    assert_eq!(report.failures, 0);
    assert_eq!(report.jobs_closed, 1);
    world
        .assert_finished(world.claims[0][0].attempt_id, "deleted")
        .await;
    let mut kept = world.cluster.job_names();
    kept.sort();
    assert_eq!(kept, [orphans.live.clone(), UNMANAGED.to_owned()]);
    let live = world.row(world.claims[1][0].attempt_id).await.expect("row");
    assert_ne!(live.0, "finished");

    orphans.end_the_run().await;
    world.advance(59 * 60);
    let report = reaper.pass().await;
    assert_eq!((report.failures, report.worktrees_removed), (0, 0));
    assert_eq!(orphans.directories(), with_notes);
    world.advance(60);
    let report = reaper.pass().await;
    assert_eq!((report.failures, report.worktrees_removed), (0, 2));
    assert_eq!(orphans.directories(), ["notes"]);
    assert_eq!(world.cluster.job_names().len(), 2);

    // A failed call does not stop the pass.
    let orphans = Orphans::new().await;
    let world = &orphans.world;
    orphans.end_the_run().await;
    world.advance(60 * 60);
    world.cluster.fail("DELETE", &orphans.abandoned, 500, 1);
    let report = orphans.reaper().pass().await;
    assert_eq!(report.failures, 1);
    assert_eq!(report.jobs_deleted, 1);
    assert_eq!(report.jobs_closed, 0);
    assert_eq!(report.worktrees_removed, 2);
    assert!(!world.cluster.job_names().contains(&ORPHAN.to_owned()));
    assert!(world.cluster.job_names().contains(&orphans.abandoned));
}

/// A create that timed out can be stored after the Job was found gone and its row was closed.
#[tokio::test]
async fn reaper_removes_a_job_stored_after_its_row_was_closed() {
    let world = World::bare().await;
    let mut kept = Vec::new();
    let mut attempts = Vec::new();
    for (index, (outcome, removed)) in [
        (AttemptOutcome::Deleted, true),
        (AttemptOutcome::ClusterUnavailable, true),
        (AttemptOutcome::LeaseLost, true),
        (AttemptOutcome::Rejected, true),
        // These Jobs ended by themselves and stay until their TTL.
        (AttemptOutcome::Succeeded, false),
        (AttemptOutcome::Evicted, false),
        (AttemptOutcome::Adapter(AdapterFailure::Timeout), false),
    ]
    .into_iter()
    .enumerate()
    {
        let step = insert_ready_steps(&world.db, 1, start()).await[0];
        let claim = claim_step(&world.db, &world.clock, step).await;
        let grant = world
            .open(claim.project_id, &format!("closed-{index}"))
            .await;
        let name = submit(&world, &claim, grant).await;
        world
            .ledger()
            .finish(&actor(), claim.attempt_id, &outcome)
            .await
            .expect("close the row");
        if !removed {
            kept.push(name);
        }
        attempts.push((claim.attempt_id, outcome.label()));
    }

    let ledger: Arc<dyn JobLedger> = world.ledger();
    let cluster: Arc<dyn JobCluster> = world.client();
    let reaper = JobReaper::new(ledger, cluster, world.clock.clone(), actor());
    let report = reaper.pass().await;
    assert_eq!(world.cluster.job_names(), kept);
    assert_eq!(report.failures, 0);
    assert_eq!(report.jobs_deleted, 4);
    assert_eq!(report.jobs_closed, 0, "the rows were closed before");
    for (attempt, outcome) in attempts {
        world.assert_finished(attempt, outcome).await;
    }
    assert_eq!(reaper.pass().await.jobs_deleted, 0);
}
