//! Adapter test for the run-command port. The pool is closed before use, so the adapter sees the
//! same failure as an unreachable database and no PostgreSQL fixture is needed.

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use olympus_app::runs::{RunCommands, StartRunCommand, StartRunError};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    workflow::request_key::RequestKey,
};
use olympus_postgres::{PgPool, PgRunCommands};
use olympus_testkit::ManualClock;
use serde_json::json;
use uuid::Uuid;

fn command() -> StartRunCommand {
    StartRunCommand {
        project_id: ProjectId::from_uuid(Uuid::now_v7()),
        request_key: RequestKey::try_from("closed-pool-run".to_owned())
            .expect("validate fixture request key"),
        task_id: TaskId::from_uuid(Uuid::now_v7()),
        expected_task_revision: 1,
        workflow_key: "default".into(),
        expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}}))
            .expect("parse fixture role policy"),
        budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null}))
            .expect("parse fixture budget"),
        route: serde_json::from_value(
            json!({"schema_version":1,"kind":"production_only","targets":["production"]}),
        )
        .expect("parse fixture route"),
        actor: Actor::System,
    }
}

#[tokio::test]
async fn start_run_reports_unavailable_database() {
    let pool = PgPool::connect_lazy("postgres://olympus_app@127.0.0.1:1/none")
        .expect("build lazy pool");
    pool.close().await;

    let now = Utc
        .with_ymd_and_hms(2026, 6, 1, 12, 0, 0)
        .single()
        .expect("fixed test instant");
    let clock: SharedClock = Arc::new(ManualClock::new(now));
    let runs = PgRunCommands::new(pool, clock);

    let Err(err) = runs.start(command()).await else {
        panic!("a closed pool must not start a run");
    };
    assert!(
        matches!(err, StartRunError::Unavailable),
        "a closed pool must map to StartRunError::Unavailable"
    );
}
