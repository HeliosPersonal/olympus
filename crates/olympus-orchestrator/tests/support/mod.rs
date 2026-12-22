//! Shared fixture of the queue load and recovery tests: database, project, graph, runs and
//! approvals. Tests query through `db.admin`; only orchestrators and `app` use `olympus_app`.

pub mod doubles;
pub mod load;
pub mod measure;
pub mod process;

use std::sync::Arc;
use std::time::{Duration, Instant};

use olympus_app::capacity::CapacityControl;
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId, RunId},
    workflow::{graph::WorkflowGraph, semantics::SemanticsPolicy},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity,
    workflow::{
        revisions::publish_revision,
        signals::{NewSignal, SignalKind, record_signal},
        start_run::{RequestKey, StartRunCommand, StartRunOutput, start_run_with_policy},
    },
};
use olympus_testkit::{TestDb, fixtures, new_id};
use serde_json::{Value, json};

/// The two app connections the test itself may hold (the limit in the connection assertion).
const TEST_APP_CONNECTIONS: u32 = 2;

/// One scenario at a time: the `olympus_app` role limit is shared by the whole cluster.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub struct Profile(Value);

impl Profile {
    pub fn load() -> Self {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/queue-load/profile.json"
        ));
        Self(serde_json::from_str(text).expect("the load profile is valid JSON"))
    }

    pub fn number(&self, key: &str) -> u64 {
        self.0[key]
            .as_u64()
            .unwrap_or_else(|| panic!("the load profile has the number {key}"))
    }

    pub fn entries(&self) -> Vec<(String, u64)> {
        let object = self.0.as_object().expect("the load profile is an object");
        object
            .keys()
            .map(|key| (key.clone(), self.number(key)))
            .collect()
    }
}

pub struct Cluster {
    pub db: TestDb,
    pub app: sqlx::PgPool,
    pub profile: Profile,
    pub project: ProjectId,
    pub capacity: PgCapacity,
    _serial: tokio::sync::MutexGuard<'static, ()>,
}

fn queue_load_graph() -> WorkflowGraph {
    let nodes: Vec<Value> = [
        ("prep", "agent", json!({})),
        ("dev", "agent", json!({})),
        ("qa", "agent", json!({})),
        ("join_dq", "join", json!({})),
        ("approval", "human", json!({})),
        ("ship", "operation", json!({"operation":"ci"})),
    ]
    .into_iter()
    .map(|(key, kind, config)| json!({"key":key,"kind":kind,"title":key,"role":null,"config":config}))
    .collect();
    let edges: Vec<Value> = [
        ("prep", "dev"),
        ("prep", "qa"),
        ("dev", "join_dq"),
        ("qa", "join_dq"),
        ("join_dq", "approval"),
        ("approval", "ship"),
    ]
    .into_iter()
    .map(|(from, to)| json!({"from":from,"to":to,"kind":"next","max_iterations":null}))
    .collect();
    serde_json::from_value(json!({"schema_version":1,"nodes":nodes,"edges":edges}))
        .expect("the queue_load graph deserializes")
}

impl Cluster {
    /// A fresh database with the project and graph, and the shared cap set to `cap`.
    pub async fn start(cap: i32) -> Self {
        let serial = SERIAL.lock().await;
        let db = TestDb::fresh().await;
        // Close the harness app pool so the measured connections are the test's two and the workers'.
        db.app.close().await;
        let app = sqlx::postgres::PgPoolOptions::new()
            .max_connections(TEST_APP_CONNECTIONS)
            .connect(&db.url_for("olympus_app", &db.name))
            .await
            .expect("connect the test application pool");
        let project = fixtures::insert_project(&db, "queue-load").await;
        publish_revision(
            &db.admin,
            &SystemClock,
            project,
            "queue_load",
            &queue_load_graph(),
            &Actor::System,
        )
        .await
        .expect("publish the queue_load graph");
        let capacity = PgCapacity::new(app.clone(), Arc::new(SystemClock));
        capacity
            .set_max_active(&Actor::System, cap)
            .await
            .expect("set the agent job cap");
        Self {
            db,
            app,
            profile: Profile::load(),
            project,
            capacity,
            _serial: serial,
        }
    }

    pub async fn set_cap(&self, cap: i32) {
        self.capacity
            .set_max_active(&Actor::System, cap)
            .await
            .expect("set the agent job cap");
    }

    /// Starts `count` runs, each on its own task, pinned by `policy`.
    pub async fn start_runs(&self, count: u64, policy: &SemanticsPolicy) -> Vec<StartRunOutput> {
        let mut outputs = Vec::new();
        for _ in 0..count {
            let key = new_id().simple().to_string();
            let task = fixtures::insert_task(&self.db, self.project, &key, "Load task").await;
            let command = StartRunCommand {
                project_id: self.project,
                request_key: RequestKey::try_from(key).expect("a simple UUID is a request key"),
                task_id: task.id,
                expected_task_revision: 1,
                workflow_key: "queue_load".into(),
                expected_workflow_revision: None,
                source_revision: "a".repeat(40),
                role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}}))
                    .expect("parse the role policy"),
                budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null}))
                    .expect("parse the budget"),
                route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]}))
                    .expect("parse the route"),
                actor: Actor::System,
            };
            let output = start_run_with_policy(&self.app, &SystemClock, command, policy)
                .await
                .expect("start a load run");
            outputs.push(output);
        }
        outputs
    }

    pub async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.admin)
            .await
            .unwrap_or_else(|error| panic!("count query failed: {sql}: {error}"))
    }

    /// Polls `sql` (one bigint) until it is at least `at_least`.
    pub async fn wait_count(&self, what: &str, sql: &str, at_least: i64, within: Duration) {
        let deadline = Instant::now() + within;
        loop {
            let seen = self.count(sql).await;
            if seen >= at_least {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: saw {seen}, need {at_least}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Approves up to `limit` of the oldest runs whose `approval` step is waiting.
    pub async fn approve_waiting(&self, limit: i64) -> usize {
        let runs: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT r.id FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id WHERE s.node_key='approval' AND s.status='waiting' ORDER BY r.created_at, r.id LIMIT $1")
            .bind(limit)
            .fetch_all(&self.db.admin)
            .await
            .expect("list waiting approvals");
        for run in &runs {
            let signal = NewSignal {
                project_id: self.project,
                run_id: RunId(*run),
                node_key: "approval".into(),
                iteration: None,
                correlation_id: "decision".into(),
                kind: SignalKind::Approval,
                source: Actor::Owner(MemberId(new_id())),
                payload: json!({"decision":"approved"}),
            };
            record_signal(&self.app, &SystemClock, signal)
                .await
                .expect("approve a waiting run");
        }
        runs.len()
    }

    /// Approves every waiting run until all `runs` runs have succeeded.
    pub async fn drain(&self, runs: u64) {
        let within = Duration::from_millis(self.profile.number("drain_timeout_ms"));
        let deadline = Instant::now() + within;
        loop {
            self.approve_waiting(i64::MAX).await;
            let done = self
                .count("SELECT count(*) FROM olympus.run WHERE status='succeeded'")
                .await;
            if done == runs as i64 {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "only {done} of {runs} runs succeeded within {within:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
