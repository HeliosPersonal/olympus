//! A run on the default workflow, driven to its approval.

use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::PgPool;

use olympus_domain::{
    clock::Clock,
    domain::{actor::Actor, status::NodeKind},
    ids::{MemberId, ProjectId, RunId},
    workflow::{request_key::RequestKey, signals::SignalOutcome},
};
use olympus_postgres::{
    storage::claims::{ClaimConfig, ClaimRef, claim_next},
    workflow::{
        receipts::{StepReceipt, StepResult, commit_result},
        seed::create_project_with_default_workflow,
        signals::{NewSignal, SignalError, SignalKind, begin_wait, record_signal},
        start_run::{StartRunCommand, start_run},
    },
};

use super::release_source_sha;
use crate::{ManualClock, TestDb, fixtures::insert_task, new_id};

/// A project with the default workflow and no release target.
pub async fn release_project(db: &TestDb, clock: &Arc<ManualClock>, slug: &str) -> ProjectId {
    create_project_with_default_workflow(&db.app, clock.as_ref(), slug, slug, &Actor::System)
        .await
        .expect("create the project")
}

/// Starts one run of a new task on the default workflow.
pub async fn start_release_run(
    db: &TestDb,
    clock: &Arc<ManualClock>,
    project: ProjectId,
    task_key: &str,
) -> RunId {
    let task = insert_task(db, project, task_key, "Release task").await;
    let parse = |value: Value| value.to_string();
    let command = StartRunCommand {
        project_id: project,
        task_id: task.id,
        request_key: RequestKey::try_from(format!("release-{task_key}")).expect("request key"),
        expected_task_revision: 1,
        workflow_key: "default".into(),
        expected_workflow_revision: None,
        source_revision: release_source_sha(),
        role_policy: serde_json::from_str(&parse(json!({"schema_version":1,"roles":{}})))
            .expect("role policy"),
        budget: serde_json::from_str(&parse(json!({"schema_version":1,
            "max_wall_clock_ms":7_200_000,"max_attempts_per_step":3,"max_cost_usd_micros":null})))
        .expect("budget"),
        route: serde_json::from_str(&parse(
            json!({"schema_version":1,"kind":"production_only","targets":["production"]}),
        ))
        .expect("route"),
        actor: Actor::System,
    };
    start_run(&db.app, clock.as_ref(), command)
        .await
        .expect("start the run")
        .run
        .id
}

/// Drives the only live run of the database until its `approval` step waits.
pub async fn advance_to_approval(db: &TestDb, clock: &Arc<ManualClock>, run: RunId) {
    let config = ClaimConfig::default();
    for _ in 0..20 {
        let claim = claim_next(&db.app, clock.as_ref(), "release-fixture", &config)
            .await
            .expect("claim")
            .expect("a ready step");
        assert_eq!(claim.run_id, run, "a step of another run was ready");
        if claim.node_kind == NodeKind::Human {
            let mut conn = db.app.acquire().await.expect("connection");
            begin_wait(&mut conn, clock.as_ref(), &claim)
                .await
                .expect("begin the wait");
            return;
        }
        let result = if claim.node_kind == NodeKind::Gate {
            StepResult::GatePassed
        } else {
            StepResult::Succeeded
        };
        commit_result(
            &db.app,
            clock.as_ref(),
            &Actor::System,
            StepReceipt {
                claim: ClaimRef {
                    step_id: claim.step_id,
                    fencing_token: claim.fencing_token,
                },
                result,
                artifacts: Vec::new(),
                detail: json!({}),
            },
        )
        .await
        .expect("commit");
    }
    panic!("the approval step never became ready");
}

/// Records the owner's `approved` decision on the `approval` node.
pub async fn approve_release(
    app: &PgPool,
    clock: &Arc<ManualClock>,
    project: ProjectId,
    run: RunId,
    subject: Value,
) -> Result<SignalOutcome, SignalError> {
    record_signal(
        app,
        clock.as_ref(),
        NewSignal {
            project_id: project,
            run_id: run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: "decision".into(),
            kind: SignalKind::Approval,
            source: Actor::Owner(MemberId(new_id())),
            payload: json!({"decision":"approved","subject":subject,"comment":"",
                "auth_time":clock.now()}),
        },
    )
    .await
}
