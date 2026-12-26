//! The set-up of the slice, one restartable orchestrator and the waits of the lifecycle.

use std::{
    future::Future,
    time::{Duration, Instant},
};

use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, TaskId},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::workflow::{
    seed::create_project_with_default_workflow,
    start_run::{RequestKey, StartRunCommand, start_run},
};
use olympus_testkit::{TestDb, fixtures, release::release_digest};
use serde_json::json;
use sqlx::PgPool;
use tokio::{sync::oneshot, task::JoinHandle};

use crate::harness::{
    Dirs, PROJECT_SLUG, SliceError, WorldInfo, orchestrator::run_orchestrator, world::World,
};

pub const TARGET: &str = "constant-learning-production";
pub const BUILD_WORKFLOW: &str =
    "fixture-owner/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";
const DEADLINE: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(200);

/// The digest live before the run.
pub fn d0() -> String {
    release_digest('2')
}

/// The candidate, which the harness completer records as built.
pub fn d1() -> String {
    release_digest('1')
}

/// `work`, or a failure that says what did not end.
pub async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(DEADLINE, work)
        .await
        .unwrap_or_else(|_| panic!("{what} did not end within {DEADLINE:?}"))
}

/// The number of rows of `from`, a table with an optional condition.
pub async fn count(admin: &PgPool, from: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{from}"))
        .fetch_one(admin)
        .await
        .expect("count rows")
}

/// One running orchestrator. A restart stops it and starts another one.
pub struct Orchestrator {
    stop: oneshot::Sender<()>,
    handle: JoinHandle<Result<(), SliceError>>,
}

impl Orchestrator {
    pub async fn stop(self) {
        assert!(!self.handle.is_finished(), "the orchestrator ended alone");
        self.stop.send(()).expect("the orchestrator listens");
        within("the stop of the orchestrator", self.handle)
            .await
            .expect("the orchestrator did not panic")
            .expect("the orchestrator stopped cleanly");
    }
}

pub struct Slice {
    pub db: TestDb,
    pub project: ProjectId,
    pub task: TaskId,
    pub dirs: Dirs,
    pub world: World,
    pub info: WorldInfo,
    key: String,
    _scratch: tempfile::TempDir,
}

impl Slice {
    /// The database, the project, task `T-1`, the work directories and the world, with `D0` as
    /// the live digest of the release target.
    pub async fn set_up() -> Self {
        let db = TestDb::fresh().await;
        let project = create_project_with_default_workflow(
            &db.app,
            &SystemClock,
            PROJECT_SLUG,
            "Constant Learning",
            &Actor::System,
        )
        .await
        .expect("create the project");
        let task = fixtures::insert_task(&db, project, "T-1", "Seed task").await;
        let scratch = tempfile::tempdir().expect("a scratch directory");
        let dirs = Dirs {
            work: scratch.path().join("work"),
            artifacts: scratch.path().join("artifacts"),
        };
        std::fs::create_dir_all(&dirs.work).expect("create the work directory");
        std::fs::create_dir_all(&dirs.artifacts).expect("create the artifact root");
        let world = within(
            "the start of the world",
            World::start(db.app.clone(), db.admin.clone(), dirs.clone()),
        )
        .await
        .expect("start the world");
        let info = world.info().clone();
        let key = std::fs::read_to_string(dirs.work.join("github-app.pem")).expect("the app key");
        let set = sqlx::query("UPDATE olympus.release_target SET base_digest = $1")
            .bind(d0())
            .execute(&db.admin)
            .await
            .expect("the live digest");
        assert_eq!(set.rows_affected(), 1, "L1: one release target to prepare");
        Self {
            db,
            project,
            task: task.id,
            dirs,
            world,
            info,
            key,
            _scratch: scratch,
        }
    }

    pub async fn start_run(&self) -> RunId {
        let command = StartRunCommand {
            project_id: self.project,
            request_key: RequestKey::try_from("poc-lifecycle-1").expect("a request key"),
            task_id: self.task,
            expected_task_revision: 1,
            workflow_key: "default".to_owned(),
            expected_workflow_revision: None,
            source_revision: self.info.source_revision.clone(),
            role_policy: serde_json::from_value(json!({"schema_version": 1, "roles": {}}))
                .expect("a role policy"),
            budget: serde_json::from_value(json!({
                "schema_version": 1,
                "max_wall_clock_ms": 14_400_000,
                "max_attempts_per_step": 3,
                "max_cost_usd_micros": null
            }))
            .expect("a budget"),
            route: serde_json::from_value(json!({
                "schema_version": 1,
                "kind": "production_only",
                "targets": ["production"]
            }))
            .expect("a route"),
            actor: Actor::System,
        };
        within(
            "the start of the run",
            start_run(&self.db.app, &SystemClock, command),
        )
        .await
        .expect("start the run")
        .run
        .id
    }

    /// A new orchestrator with pools of its own, from PostgreSQL and the work directory.
    pub fn orchestrator(&self) -> Orchestrator {
        let url = self.db.url_for("olympus_app", &self.db.name);
        let (dirs, info, key) = (self.dirs.clone(), self.info.clone(), self.key.clone());
        let (stop, stopped) = oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            run_orchestrator(&url, &dirs, &info, &key, async {
                // A dropped sender stops the orchestrator too.
                let _ = stopped.await;
            })
            .await
        });
        Orchestrator { stop, handle }
    }

    /// Polls until `sql`, which counts rows of the run, is above zero.
    pub async fn wait_for(&self, what: &str, run: RunId, sql: &str, orchestrator: &Orchestrator) {
        let started = Instant::now();
        loop {
            let found: i64 = sqlx::query_scalar(sql)
                .bind(run.as_uuid())
                .fetch_one(&self.db.admin)
                .await
                .expect("poll the run");
            if found > 0 {
                return;
            }
            let state: String = sqlx::query_scalar(
                "SELECT r.status::text || ' ' || COALESCE(r.status_reason, '') || '; ' || \
                 COALESCE((SELECT string_agg(s.node_key || '#' || s.iteration || '=' || \
                 s.status::text, ', ' ORDER BY s.created_at) FROM olympus.step s \
                 WHERE s.run_id = r.id), '') FROM olympus.run r WHERE r.id = $1",
            )
            .bind(run.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("read the run state");
            assert!(
                !orchestrator.handle.is_finished() && state.starts_with("running "),
                "the run or its orchestrator ended before {what}: {state}"
            );
            assert!(
                started.elapsed() < DEADLINE,
                "{what} was not reached within {DEADLINE:?}: {state}"
            );
            tokio::time::sleep(POLL).await;
        }
    }
}
