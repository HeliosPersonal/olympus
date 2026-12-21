//! Exercise real persistence paths for nullable IDs and approval decisions.
#![allow(clippy::disallowed_methods)]
use chrono::Utc;
use olympus_core::{
    clock::Clock,
    testing::{ManualClock, TestDb},
};
async fn signal_fixture(
    is_wait: bool,
    timer_wait: bool,
) -> (
    TestDb,
    ManualClock,
    olympus_core::ids::ProjectId,
    olympus_core::ids::RunId,
) {
    use olympus_core::{
        domain::{actor::Actor, status::NodeKind},
        ids::{TaskId, new_id},
        workflow::{
            graph::WorkflowGraph,
            revisions::publish_revision,
            seed::create_project_with_default_workflow,
            start_run::{RequestKey, StartRunCommand, start_run},
        },
    };
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let project = create_project_with_default_workflow(
        &db.app,
        &clock,
        "signal-test",
        "Test",
        &Actor::System,
    )
    .await
    .expect("test operation succeeds");
    let mut graph = WorkflowGraph::default_graph();
    if is_wait {
        let node = graph
            .nodes
            .iter_mut()
            .find(|node| node.key == "approval")
            .expect("test operation succeeds");
        node.kind = NodeKind::Wait;
        node.config = if timer_wait {
            serde_json::json!({"delay_ms":1000})
        } else {
            serde_json::json!({"correlation_id":"ci-result","timeout_ms":900000})
        };
    }
    publish_revision(&db.app, &clock, project, "default", &graph, &Actor::System)
        .await
        .expect("test operation succeeds");
    let task = TaskId(new_id());
    sqlx::query("INSERT INTO olympus.task (id, project_id, task_key, title, created_at, updated_at) VALUES ($1,$2,'T-1','Task',now(),now())").bind(task.0).bind(project.0).execute(&db.admin).await.expect("test operation succeeds");
    let output = start_run(&db.app, &clock, StartRunCommand {
        project_id: project, task_id: task, request_key: RequestKey::try_from("signal-test").expect("test operation succeeds"), expected_task_revision: 1,
        workflow_key: "default".into(), expected_workflow_revision: None, source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(serde_json::json!({"schema_version":1,"roles":{}})).expect("test operation succeeds"),
        budget: serde_json::from_value(serde_json::json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null})).expect("test operation succeeds"),
        route: serde_json::from_value(serde_json::json!({"schema_version":1,"kind":"production_only","targets":["production"]})).expect("test operation succeeds"), actor: Actor::System,
    }).await.expect("test operation succeeds");
    (db, clock, project, output.run.id)
}

async fn claim_approval(
    db: &TestDb,
    clock: &ManualClock,
    run: olympus_core::ids::RunId,
) -> olympus_core::storage::claims::Claim {
    use olympus_core::storage::claims::{ClaimConfig, claim_next};
    sqlx::query("UPDATE olympus.step SET status=CASE WHEN node_key='approval' THEN 'ready'::olympus.step_status ELSE 'pending'::olympus.step_status END WHERE run_id=$1").bind(run.0).execute(&db.admin).await.expect("test operation succeeds");
    let claim = claim_next(&db.app, clock, "wait-test", &ClaimConfig::default())
        .await
        .expect("test operation succeeds")
        .expect("test operation succeeds");
    assert_eq!(claim.node_key, "approval");
    claim
}

#[tokio::test]
async fn nullable_ids_round_trip_through_history() {
    use olympus_core::{
        domain::actor::Actor,
        storage::history::{NewHistory, append},
    };
    let (db, clock, project, run) = signal_fixture(false, false).await;
    let claim = claim_approval(&db, &clock, run).await;
    for (step, attempt) in [(None, None), (Some(claim.step_id), Some(claim.attempt_id))] {
        let event = NewHistory {
            project_id: project,
            run_id: run,
            step_id: step,
            attempt_id: attempt,
            event_name: "workflow.step.ready",
            from_status: None,
            to_status: None,
            cause: None,
            actor: Actor::System,
            payload: serde_json::json!({}),
            occurred_at: clock.now(),
        };
        let seq = append(&mut db.app.acquire().await.unwrap(), &event)
            .await
            .unwrap();
        let actual: (Option<uuid::Uuid>, Option<uuid::Uuid>) = sqlx::query_as(
            "SELECT step_id, attempt_id FROM olympus.execution_history WHERE seq=$1",
        )
        .bind(seq)
        .fetch_one(&db.admin)
        .await
        .unwrap();
        assert_eq!(actual, (step.map(|id| id.0), attempt.map(|id| id.0)));
    }
}

#[tokio::test]
async fn approval_decisions_round_trip_through_signal() {
    use olympus_core::{
        domain::actor::Actor,
        ids::{MemberId, new_id},
        workflow::signals::{NewSignal, SignalKind, SignalOutcome, begin_wait, record_signal},
    };
    for decision in ["approved", "rejected"] {
        let (db, clock, project, run) = signal_fixture(false, false).await;
        let claim = claim_approval(&db, &clock, run).await;
        begin_wait(&mut db.app.acquire().await.unwrap(), &clock, &claim)
            .await
            .unwrap();
        let outcome = record_signal(
            &db.app,
            &clock,
            NewSignal {
                project_id: project,
                run_id: run,
                node_key: "approval".into(),
                iteration: None,
                correlation_id: "decision".into(),
                kind: SignalKind::Approval,
                source: Actor::Owner(MemberId(new_id())),
                payload: serde_json::json!({"decision":decision}),
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            outcome,
            SignalOutcome::Recorded { consumed: true, .. }
        ));
        let actual: String =
            sqlx::query_scalar("SELECT decision::text FROM olympus.approval WHERE run_id=$1")
                .bind(run.0)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        assert_eq!(actual, decision);
    }
}
