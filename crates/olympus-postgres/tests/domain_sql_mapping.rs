//! Exercise real persistence paths for nullable IDs and approval decisions.
#![allow(clippy::disallowed_methods)]
use chrono::Utc;
use olympus_domain::clock::Clock;
use olympus_testkit::{ManualClock, TestDb};
async fn signal_fixture(
    is_wait: bool,
    timer_wait: bool,
) -> (
    TestDb,
    ManualClock,
    olympus_domain::ids::ProjectId,
    olympus_domain::ids::RunId,
) {
    signal_fixture_with_graph(is_wait, timer_wait, None).await
}

async fn signal_fixture_with_graph(
    is_wait: bool,
    timer_wait: bool,
    custom_graph: Option<olympus_domain::workflow::graph::WorkflowGraph>,
) -> (
    TestDb,
    ManualClock,
    olympus_domain::ids::ProjectId,
    olympus_domain::ids::RunId,
) {
    use olympus_domain::{
        domain::actor::Actor, domain::status::NodeKind, ids::TaskId, workflow::graph::WorkflowGraph,
    };
    use olympus_postgres::{
        workflow::revisions::publish_revision,
        workflow::seed::create_project_with_default_workflow, workflow::start_run::RequestKey,
        workflow::start_run::StartRunCommand, workflow::start_run::start_run,
    };
    use olympus_testkit::new_id;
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
    let mut graph = custom_graph.unwrap_or_else(WorkflowGraph::default_graph);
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
    run: olympus_domain::ids::RunId,
) -> olympus_postgres::storage::claims::Claim {
    use olympus_postgres::{storage::claims::ClaimConfig, storage::claims::claim_next};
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
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{storage::history::NewHistory, storage::history::append};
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
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::{
        workflow::signals::NewSignal, workflow::signals::SignalKind,
        workflow::signals::SignalOutcome, workflow::signals::begin_wait,
        workflow::signals::record_signal,
    };
    use olympus_testkit::new_id;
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

async fn operation_step(
    db: &TestDb,
    clock: &ManualClock,
    project: olympus_domain::ids::ProjectId,
    run: olympus_domain::ids::RunId,
) -> olympus_postgres::workflow::transitions::StepRow {
    use olympus_domain::{domain::status::NodeKind, domain::status::StepStatus};
    use olympus_postgres::workflow::transitions::StepRow;
    let claim = claim_approval(db, clock, run).await;
    StepRow {
        id: claim.step_id,
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        node_kind: NodeKind::Gate,
        iteration: 0,
        status: StepStatus::Claimed,
        fencing_token: claim.fencing_token,
        attempt_count: 1,
        max_attempts: 3,
        available_at: clock.now(),
    }
}

#[tokio::test]
async fn operation_state_variants_round_trip_through_reserve() {
    use olympus_domain::workflow::operations::OperationState;
    use olympus_postgres::workflow::operations::reserve;
    let (db, clock, project, run) = signal_fixture(false, false).await;
    let step = operation_step(&db, &clock, project, run).await;
    let mut conn = db.app.acquire().await.unwrap();
    let initial = reserve(
        &mut conn,
        &clock,
        &step,
        "test",
        serde_json::json!({"input":1}),
    )
    .await
    .unwrap();
    assert_eq!(initial.state, OperationState::Reserved);
    for (wire, expected) in [
        ("reserved", OperationState::Reserved),
        ("dispatched", OperationState::Dispatched),
        ("confirmed", OperationState::Confirmed),
        ("uncertain", OperationState::Uncertain),
        ("failed", OperationState::Failed),
    ] {
        sqlx::query(
            "UPDATE olympus.operation SET state=$1::text::olympus.operation_state WHERE id=$2",
        )
        .bind(wire)
        .bind(initial.id)
        .execute(&db.admin)
        .await
        .unwrap();
        let actual = reserve(&mut conn, &clock, &step, "different", serde_json::json!({}))
            .await
            .unwrap();
        assert_eq!(actual.state, expected);
        assert_eq!(actual.id, initial.id);
        assert_eq!(actual.kind, "test");
        assert_eq!(actual.request, serde_json::json!({"input":1}));
        let stored: String =
            sqlx::query_scalar("SELECT state::text FROM olympus.operation WHERE id=$1")
                .bind(initial.id)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        assert_eq!(stored, wire);
    }
}

#[tokio::test]
async fn operation_reserve_database_error_is_preserved() {
    use olympus_postgres::{workflow::operations::OperationError, workflow::operations::reserve};
    let (db, clock, project, run) = signal_fixture(false, false).await;
    let step = operation_step(&db, &clock, project, run).await;
    sqlx::query("DROP TABLE olympus.operation CASCADE")
        .execute(&db.admin)
        .await
        .unwrap();
    let err = reserve(
        &mut db.app.acquire().await.unwrap(),
        &clock,
        &step,
        "test",
        serde_json::json!({}),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, OperationError::Database(_)));
}

#[tokio::test]
async fn gate_failure_uses_first_matching_rework_edge() {
    use olympus_domain::{
        domain::status::StepStatus, workflow::graph::EdgeKind, workflow::graph::GraphEdge,
        workflow::graph::WorkflowGraph,
    };
    use olympus_postgres::{
        workflow::receipts::StepResult, workflow::transitions::mapped_step_status,
    };
    let mut graph = WorkflowGraph::default_graph();
    graph
        .edges
        .retain(|e| !(e.kind == EdgeKind::Rework && e.from == "oracle_gate"));
    let edge = |to: &str, limit| GraphEdge {
        from: "oracle_gate".into(),
        to: to.into(),
        kind: EdgeKind::Rework,
        max_iterations: Some(limit),
    };
    graph.edges.insert(0, edge("developer", 1));
    graph.edges.insert(1, edge("qa", 2));
    let result = StepResult::GateFailed {
        reason: "test".into(),
    };
    for expected in [StepStatus::Blocked, StepStatus::Rejected] {
        let (db, clock, project, run) =
            signal_fixture_with_graph(false, false, Some(graph.clone())).await;
        sqlx::query("UPDATE olympus.step SET iteration=1 WHERE run_id=$1 AND node_key='developer'")
            .bind(run.0)
            .execute(&db.admin)
            .await
            .unwrap();
        let mut step = operation_step(&db, &clock, project, run).await;
        step.node_key = "oracle_gate".into();
        assert_eq!(
            mapped_step_status(&mut db.app.acquire().await.unwrap(), &step, &result)
                .await
                .unwrap(),
            expected
        );
        graph.edges.swap(0, 1);
    }
}
