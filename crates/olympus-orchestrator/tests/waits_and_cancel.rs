// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
use chrono::{Duration, Utc};
use olympus_domain::clock::Clock;
use olympus_postgres::{workflow::timers::TimerOutcome, workflow::timers::fire_due};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps, new_id};
use uuid::Uuid;

// A retry timer exercises the scheduler without depending on graph settlement.
async fn retry_fixture(count: usize) -> (TestDb, ManualClock, Vec<Uuid>) {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let steps = insert_ready_steps(&db, count, clock.now()).await;
    let mut ids = Vec::new();
    for (index, step) in steps.into_iter().enumerate() {
        sqlx::query("UPDATE olympus.step SET status='blocked' WHERE id=$1")
            .bind(step.0)
            .execute(&db.admin)
            .await
            .expect("test operation succeeds");
        let id = new_id();
        sqlx::query("INSERT INTO olympus.timer (id, project_id, run_id, step_id, kind, due_at, created_at) SELECT $1, project_id, run_id, id, 'retry', $2, $3 FROM olympus.step WHERE id=$4")
            .bind(id).bind(clock.now() + Duration::milliseconds(index as i64)).bind(clock.now()).bind(step.0)
            .execute(&db.admin).await.expect("test operation succeeds");
        ids.push(id);
    }
    (db, clock, ids)
}

#[tokio::test]
async fn timer_not_due_does_not_fire() {
    let (db, clock, _) = retry_fixture(1).await;
    clock.advance(Duration::milliseconds(-1));
    assert!(
        fire_due(&db.app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    clock.advance(Duration::milliseconds(1));
    assert_eq!(
        fire_due(&db.app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .len(),
        1
    );
    assert!(
        fire_due(&db.app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
}

#[tokio::test]
async fn concurrent_fire_due_fires_once() {
    let (db, clock, ids) = retry_fixture(1).await;
    let (a, b) = tokio::join!(
        fire_due(&db.app, &clock, 100),
        fire_due(&db.app, &clock, 100)
    );
    let results: Vec<_> = a
        .expect("test operation succeeds")
        .into_iter()
        .chain(b.expect("test operation succeeds"))
        .collect();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].timer_id, ids[0]);
    assert!(matches!(results[0].outcome, TimerOutcome::Resumed));
    let (state, fired): (String, bool) =
        sqlx::query_as("SELECT state::text, fired_at IS NOT NULL FROM olympus.timer WHERE id=$1")
            .bind(ids[0])
            .fetch_one(&db.admin)
            .await
            .expect("test operation succeeds");
    assert_eq!((state.as_str(), fired), ("fired", true));
}

#[tokio::test]
async fn locked_timer_is_skipped_and_limit_bounds_candidates() {
    let (db, clock, ids) = retry_fixture(2).await;
    clock.advance(Duration::milliseconds(2));
    let mut lock = db.admin.begin().await.expect("test operation succeeds");
    sqlx::query("SELECT id FROM olympus.timer WHERE id=$1 FOR UPDATE")
        .bind(ids[0])
        .fetch_one(&mut *lock)
        .await
        .expect("test operation succeeds");
    let first = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        fire_due(&db.app, &clock, 1),
    )
    .await
    .expect("locked timer must be skipped")
    .expect("test operation succeeds");
    assert!(
        first.is_empty(),
        "limit applies to candidates, not successful fires"
    );
    lock.commit().await.expect("test operation succeeds");
    let next = fire_due(&db.app, &clock, 1)
        .await
        .expect("test operation succeeds");
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].timer_id, ids[0]);
    let last = fire_due(&db.app, &clock, 1)
        .await
        .expect("test operation succeeds");
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].timer_id, ids[1]);
}

#[tokio::test]
async fn stale_timer_is_cancelled() {
    let (db, clock, ids) = retry_fixture(1).await;
    sqlx::query("UPDATE olympus.step SET status='ready' WHERE id=(SELECT step_id FROM olympus.timer WHERE id=$1)")
        .bind(ids[0]).execute(&db.admin).await.expect("test operation succeeds");
    let result = fire_due(&db.app, &clock, 100)
        .await
        .expect("test operation succeeds");
    assert_eq!(result.len(), 1);
    assert!(matches!(result[0].outcome, TimerOutcome::Cancelled));
    let (state, fired): (String, bool) =
        sqlx::query_as("SELECT state::text, fired_at IS NOT NULL FROM olympus.timer WHERE id=$1")
            .bind(ids[0])
            .fetch_one(&db.admin)
            .await
            .expect("test operation succeeds");
    assert_eq!((state.as_str(), fired), ("cancelled", false));
}

#[tokio::test]
async fn fire_due_rejects_invalid_limits() {
    let (db, clock, _) = retry_fixture(0).await;
    for limit in [0, -1, 501] {
        assert!(matches!(
            fire_due(&db.app, &clock, limit).await,
            Err(olympus_postgres::workflow::timers::TimerError::InvalidLimit)
        ));
    }
}

#[tokio::test]
async fn cancel_with_no_claimed_step_finishes_immediately() {
    use olympus_domain::{domain::actor::Actor, ids::RunId};
    use olympus_postgres::{workflow::cancel::CancelOutcome, workflow::cancel::cancel_run};
    let (db, clock, ids) = retry_fixture(1).await;
    let run: Uuid = sqlx::query_scalar("SELECT run_id FROM olympus.timer WHERE id=$1")
        .bind(ids[0])
        .fetch_one(&db.admin)
        .await
        .expect("test operation succeeds");
    let outcome = cancel_run(&db.app, &clock, RunId(run), &Actor::System, "requested")
        .await
        .expect("test operation succeeds");
    assert!(matches!(
        outcome,
        CancelOutcome::Requested { cancelling: false }
    ));
    let state: (String, bool) =
        sqlx::query_as("SELECT status::text, finished_at IS NOT NULL FROM olympus.run WHERE id=$1")
            .bind(run)
            .fetch_one(&db.admin)
            .await
            .expect("test operation succeeds");
    assert_eq!((state.0.as_str(), state.1), ("cancelled", true));
    let (step, timer): (String, String) = sqlx::query_as("SELECT s.status::text,t.state::text FROM olympus.timer t JOIN olympus.step s ON s.id=t.step_id WHERE t.id=$1").bind(ids[0]).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!((step.as_str(), timer.as_str()), ("cancelled", "cancelled"));
    assert!(matches!(
        cancel_run(&db.app, &clock, RunId(run), &Actor::System, "requested")
            .await
            .expect("test operation succeeds"),
        CancelOutcome::AlreadyTerminal
    ));
}

#[tokio::test]
async fn cancel_deadline_forces_cancelled() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::ClaimError, storage::claims::ClaimRef,
        storage::claims::claim_next, storage::claims::heartbeat, workflow::cancel::CancelOutcome,
        workflow::cancel::cancel_run, workflow::cancel::enforce_deadlines,
    };
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    insert_ready_steps(&db, 1, clock.now()).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "cancel-test", &cfg)
        .await
        .expect("test operation succeeds")
        .expect("test operation succeeds");
    let reference = ClaimRef {
        step_id: claim.step_id,
        fencing_token: claim.fencing_token,
    };
    assert!(matches!(
        cancel_run(&db.app, &clock, claim.run_id, &Actor::System, "stop")
            .await
            .expect("test operation succeeds"),
        CancelOutcome::Requested { cancelling: true }
    ));
    assert!(
        heartbeat(&db.app, &clock, &reference, &cfg)
            .await
            .expect("test operation succeeds")
            .cancel_requested
    );
    clock.advance(Duration::milliseconds(59_999));
    assert!(
        enforce_deadlines(&db.app, &clock)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    clock.advance(Duration::milliseconds(1));
    assert_eq!(
        enforce_deadlines(&db.app, &clock)
            .await
            .expect("test operation succeeds"),
        vec![claim.run_id]
    );
    let state: (String, String, String) = sqlx::query_as("SELECT r.status::text,s.status::text,a.status::text FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id JOIN olympus.attempt a ON a.step_id=s.id WHERE s.id=$1").bind(claim.step_id.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2.as_str()),
        ("cancelled", "cancelled", "cancelled")
    );
    assert!(matches!(
        heartbeat(&db.app, &clock, &reference, &cfg).await,
        Err(ClaimError::Stale { .. })
    ));
}

async fn signal_fixture(
    is_wait: bool,
    timer_wait: bool,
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

#[tokio::test]
async fn early_callback_is_consumed_when_wait_begins() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next, workflow::signals::BeginWait,
        workflow::signals::NewSignal, workflow::signals::SignalKind,
        workflow::signals::SignalOutcome, workflow::signals::begin_wait,
        workflow::signals::record_signal,
    };
    let (db, clock, project, run) = signal_fixture(true, false).await;
    let make_signal = || NewSignal {
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "ci-result".into(),
        kind: SignalKind::Callback,
        source: Actor::Machine("github-oidc:org/repo".into()),
        payload: serde_json::json!({"status":"success"}),
    };
    let signal_id = match record_signal(&db.app, &clock, make_signal())
        .await
        .expect("test operation succeeds")
    {
        SignalOutcome::Recorded {
            signal_id,
            consumed: false,
        } => signal_id,
        other => panic!("expected unconsumed signal, got {other:?}"),
    };
    let row: (String, String) = sqlx::query_as("SELECT i.state::text,s.status::text FROM olympus.signal i JOIN olympus.step s ON s.run_id=i.run_id AND s.node_key=i.node_key WHERE i.id=$1").bind(signal_id.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!((row.0.as_str(), row.1.as_str()), ("received", "pending"));
    assert!(
        matches!(record_signal(&db.app, &clock, make_signal()).await.expect("test operation succeeds"), SignalOutcome::Duplicate { signal_id: id } if id == signal_id)
    );
    sqlx::query("UPDATE olympus.step SET status=CASE WHEN node_key='approval' THEN 'ready'::olympus.step_status ELSE 'pending'::olympus.step_status END WHERE run_id=$1").bind(run.0).execute(&db.admin).await.expect("test operation succeeds");
    let claim = claim_next(&db.app, &clock, "wait-test", &ClaimConfig::default())
        .await
        .expect("test operation succeeds")
        .expect("test operation succeeds");
    assert_eq!(claim.node_key, "approval");
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    assert!(
        matches!(begin_wait(&mut conn, &clock, &claim).await.expect("test operation succeeds"), BeginWait::Consumed { signal_id: id, .. } if id == signal_id)
    );
    let (signal, step, timers): (String, String, i64) = sqlx::query_as("SELECT i.state::text,s.status::text,(SELECT count(*) FROM olympus.timer WHERE step_id=s.id AND state='pending') FROM olympus.signal i JOIN olympus.step s ON s.run_id=i.run_id AND s.node_key=i.node_key WHERE i.id=$1").bind(signal_id.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!(
        (signal.as_str(), step.as_str(), timers),
        ("consumed", "succeeded", 0)
    );
    assert!(
        matches!(record_signal(&db.app, &clock, make_signal()).await.expect("test operation succeeds"), SignalOutcome::Duplicate { signal_id: id } if id == signal_id)
    );
}

#[tokio::test]
async fn rejected_callbacks_are_audited_without_inbox_rows() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        workflow::signals::NewSignal, workflow::signals::RejectReason,
        workflow::signals::SignalError, workflow::signals::SignalKind,
        workflow::signals::record_signal,
    };
    use olympus_testkit::fixtures::insert_project;
    let (db, clock, project, run) = signal_fixture(true, false).await;
    let foreign = insert_project(&db, "foreign").await;
    let cases = [
        (
            project,
            "approval",
            "wrong",
            Actor::Machine("github".into()),
            "unknown_correlation",
        ),
        (
            foreign,
            "approval",
            "ci-result",
            Actor::Machine("github".into()),
            "foreign_project",
        ),
        (
            project,
            "missing",
            "ci-result",
            Actor::Machine("github".into()),
            "unknown_node",
        ),
        (
            project,
            "context",
            "ci-result",
            Actor::Machine("github".into()),
            "wrong_node_kind",
        ),
        (
            project,
            "approval",
            "ci-result",
            Actor::System,
            "source_not_permitted",
        ),
    ];
    for (project_id, node, correlation, source, expected) in cases {
        let result = record_signal(
            &db.app,
            &clock,
            NewSignal {
                project_id,
                run_id: run,
                node_key: node.into(),
                iteration: None,
                correlation_id: correlation.into(),
                kind: SignalKind::Callback,
                source,
                payload: serde_json::json!({}),
            },
        )
        .await;
        let matches_reason = matches!(
            (expected, result),
            (
                "unknown_correlation",
                Err(SignalError::Rejected(RejectReason::UnknownCorrelation)),
            ) | (
                "foreign_project",
                Err(SignalError::Rejected(RejectReason::ForeignProject))
            ) | (
                "unknown_node",
                Err(SignalError::Rejected(RejectReason::UnknownNode))
            ) | (
                "wrong_node_kind",
                Err(SignalError::Rejected(RejectReason::WrongNodeKind))
            ) | (
                "source_not_permitted",
                Err(SignalError::Rejected(RejectReason::SourceNotPermitted)),
            )
        );
        assert!(matches_reason, "wrong rejection for {expected}");
        let audit_count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.audit_event WHERE event_name='signal.signal.rejected' AND payload->>'reason'=$1").bind(expected).fetch_one(&db.admin).await.expect("test operation succeeds");
        assert_eq!(audit_count, 1, "audit for {expected}");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.signal")
        .fetch_one(&db.admin)
        .await
        .expect("test operation succeeds");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn retry_timer_survives_reopening_all_pools() {
    let (db, clock, ids) = retry_fixture(1).await;
    let app_url = db.url_for("olympus_app", &db.name);
    db.app.close().await;
    db.migrator.close().await;
    db.admin.close().await;
    let app = sqlx::PgPool::connect(&app_url)
        .await
        .expect("test operation succeeds");
    clock.advance(Duration::milliseconds(1));
    let fired = fire_due(&app, &clock, 100)
        .await
        .expect("test operation succeeds");
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].timer_id, ids[0]);
    assert!(matches!(fired[0].outcome, TimerOutcome::Resumed));
    assert!(
        fire_due(&app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    app.close().await;
}

#[tokio::test]
async fn locked_run_is_skipped_then_timer_revisited() {
    let (db, clock, ids) = retry_fixture(1).await;
    let mut blocker = db.admin.begin().await.expect("test operation succeeds");
    sqlx::query("SELECT r.id FROM olympus.run r JOIN olympus.timer t ON t.run_id=r.id WHERE t.id=$1 FOR UPDATE OF r")
        .bind(ids[0]).fetch_one(&mut *blocker).await.expect("test operation succeeds");
    let skipped = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        fire_due(&db.app, &clock, 100),
    )
    .await
    .expect("busy run should not hold the scheduler")
    .expect("test operation succeeds");
    assert!(skipped.is_empty());
    blocker.commit().await.expect("test operation succeeds");
    let fired = fire_due(&db.app, &clock, 100)
        .await
        .expect("test operation succeeds");
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].timer_id, ids[0]);
}

#[tokio::test]
async fn cancel_versus_claim_never_loses_work() {
    use olympus_domain::{domain::actor::Actor, ids::RunId};
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::ClaimRef, storage::claims::claim_next,
        storage::claims::heartbeat, workflow::cancel::cancel_run,
    };
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let cfg = ClaimConfig::default();
    for _ in 0..200 {
        let step = insert_ready_steps(&db, 1, clock.now()).await[0];
        let run: Uuid = sqlx::query_scalar("SELECT run_id FROM olympus.step WHERE id=$1")
            .bind(step.0)
            .fetch_one(&db.admin)
            .await
            .expect("test operation succeeds");
        let (cancel, claimed) = tokio::join!(
            cancel_run(&db.app, &clock, RunId(run), &Actor::System, "race"),
            claim_next(&db.app, &clock, "race-worker", &cfg)
        );
        cancel.expect("test operation succeeds");
        let claimed = claimed.expect("test operation succeeds");
        let states: (String, String) = sqlx::query_as("SELECT r.status::text,s.status::text FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id WHERE s.id=$1").bind(step.0).fetch_one(&db.admin).await.expect("test operation succeeds");
        match claimed {
            None => assert_eq!(
                (states.0.as_str(), states.1.as_str()),
                ("cancelled", "cancelled")
            ),
            Some(claim) => {
                assert_eq!(claim.step_id, step);
                assert_eq!(
                    (states.0.as_str(), states.1.as_str()),
                    ("cancelling", "claimed")
                );
                let reference = ClaimRef {
                    step_id: claim.step_id,
                    fencing_token: claim.fencing_token,
                };
                assert!(
                    heartbeat(&db.app, &clock, &reference, &cfg)
                        .await
                        .expect("test operation succeeds")
                        .cancel_requested
                );
                clock.advance(Duration::milliseconds(60_000));
                olympus_postgres::workflow::cancel::enforce_deadlines(&db.app, &clock)
                    .await
                    .expect("test operation succeeds");
            }
        }
    }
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
async fn approval_resumes_run_once_and_clears_pending_decision() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::{
        workflow::signals::BeginWait, workflow::signals::NewSignal, workflow::signals::SignalKind,
        workflow::signals::SignalOutcome, workflow::signals::begin_wait,
        workflow::signals::pending_decisions, workflow::signals::record_signal,
    };
    use olympus_testkit::new_id;
    let (db, clock, project, run) = signal_fixture(false, false).await;
    let revision: (Uuid, i32) = sqlx::query_as(
        "SELECT workflow_revision_id,semantics_version FROM olympus.run WHERE id=$1",
    )
    .bind(run.0)
    .fetch_one(&db.admin)
    .await
    .expect("test operation succeeds");
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    assert!(matches!(
        begin_wait(&mut conn, &clock, &claim)
            .await
            .expect("test operation succeeds"),
        BeginWait::Waiting
    ));
    drop(conn);
    let decisions = pending_decisions(&db.app, project)
        .await
        .expect("test operation succeeds");
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].step_id, claim.step_id);
    assert_eq!(decisions[0].approval_scope.as_deref(), Some("production"));
    let owner = Actor::Owner(MemberId(new_id()));
    let make_signal = || NewSignal {
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "decision".into(),
        kind: SignalKind::Approval,
        source: owner.clone(),
        payload: serde_json::json!({"decision":"approved"}),
    };
    let signal_id = match record_signal(&db.app, &clock, make_signal())
        .await
        .expect("test operation succeeds")
    {
        SignalOutcome::Recorded {
            signal_id,
            consumed: true,
        } => signal_id,
        other => panic!("expected consumed approval: {other:?}"),
    };
    let counts: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM olympus.approval WHERE run_id=$1),(SELECT count(*) FROM olympus.step WHERE run_id=$1 AND node_key='deploy' AND status='ready'),(SELECT count(*) FROM olympus.execution_history WHERE run_id=$1)").bind(run.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!((counts.0, counts.1), (1, 1));
    assert!(
        pending_decisions(&db.app, project)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    assert!(
        matches!(record_signal(&db.app, &clock, make_signal()).await.expect("test operation succeeds"), SignalOutcome::Duplicate { signal_id: id } if id == signal_id)
    );
    let after: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM olympus.approval WHERE run_id=$1),(SELECT count(*) FROM olympus.step WHERE run_id=$1 AND node_key='deploy' AND status='ready'),(SELECT count(*) FROM olympus.execution_history WHERE run_id=$1)").bind(run.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!(after, counts);
    let actual: (Uuid, i32) = sqlx::query_as(
        "SELECT workflow_revision_id,semantics_version FROM olympus.run WHERE id=$1",
    )
    .bind(run.0)
    .fetch_one(&db.admin)
    .await
    .expect("test operation succeeds");
    assert_eq!(actual, revision);
}

#[tokio::test]
async fn callback_resumes_run_and_cancels_timeout() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        workflow::signals::BeginWait, workflow::signals::NewSignal, workflow::signals::SignalKind,
        workflow::signals::SignalOutcome, workflow::signals::begin_wait,
        workflow::signals::record_signal,
    };
    let (db, clock, project, run) = signal_fixture(true, false).await;
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    assert!(matches!(
        begin_wait(&mut conn, &clock, &claim)
            .await
            .expect("test operation succeeds"),
        BeginWait::Waiting
    ));
    drop(conn);
    let signal = NewSignal {
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "ci-result".into(),
        kind: SignalKind::Callback,
        source: Actor::Machine("github".into()),
        payload: serde_json::json!({}),
    };
    assert!(matches!(
        record_signal(&db.app, &clock, signal)
            .await
            .expect("test operation succeeds"),
        SignalOutcome::Recorded { consumed: true, .. }
    ));
    let states: (String,String,String) = sqlx::query_as("SELECT s.status::text,t.state::text,d.status::text FROM olympus.step s JOIN olympus.timer t ON t.step_id=s.id JOIN olympus.step d ON d.run_id=s.run_id AND d.node_key='deploy' WHERE s.id=$1").bind(claim.step_id.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!(
        (states.0.as_str(), states.1.as_str(), states.2.as_str()),
        ("succeeded", "cancelled", "ready")
    );
}

#[tokio::test]
async fn wait_timeout_fails_step_and_attempt() {
    use olympus_postgres::{workflow::signals::BeginWait, workflow::signals::begin_wait};
    let (db, clock, _, run) = signal_fixture(true, false).await;
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    assert!(matches!(
        begin_wait(&mut conn, &clock, &claim)
            .await
            .expect("test operation succeeds"),
        BeginWait::Waiting
    ));
    drop(conn);
    clock.advance(Duration::milliseconds(899_999));
    assert!(
        fire_due(&db.app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    clock.advance(Duration::milliseconds(1));
    let fired = fire_due(&db.app, &clock, 100)
        .await
        .expect("test operation succeeds");
    assert_eq!(fired.len(), 1);
    assert!(matches!(fired[0].outcome, TimerOutcome::Settled));
    let state: (String,String,i64) = sqlx::query_as("SELECT s.status::text,a.status::text,(SELECT count(*) FROM olympus.finding f WHERE f.step_id=s.id AND f.kind='wait_timeout') FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id WHERE s.id=$1").bind(claim.step_id.0).fetch_one(&db.admin).await.expect("test operation succeeds");
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2),
        ("failed", "failed", 1)
    );
}

#[tokio::test]
async fn waiting_step_releases_agent_slot() {
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::active_agent_slots,
        storage::claims::claim_next, workflow::signals::BeginWait, workflow::signals::begin_wait,
    };
    let (db, clock, _, run) = signal_fixture(false, false).await;
    let work = claim_next(&db.app, &clock, "agent", &ClaimConfig::default())
        .await
        .expect("test operation succeeds")
        .expect("test operation succeeds");
    assert_eq!(
        active_agent_slots(&db.app)
            .await
            .expect("test operation succeeds"),
        1
    );
    sqlx::query("UPDATE olympus.attempt SET status='succeeded', finished_at=$2 WHERE id=$1")
        .bind(work.attempt_id.0)
        .bind(clock.now())
        .execute(&db.admin)
        .await
        .expect("test operation succeeds");
    sqlx::query("UPDATE olympus.step SET status='succeeded',lease_expires_at=NULL WHERE id=$1")
        .bind(work.step_id.0)
        .execute(&db.admin)
        .await
        .expect("test operation succeeds");
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    assert!(matches!(
        begin_wait(&mut conn, &clock, &claim)
            .await
            .expect("test operation succeeds"),
        BeginWait::Waiting
    ));
    drop(conn);
    assert_eq!(
        active_agent_slots(&db.app)
            .await
            .expect("test operation succeeds"),
        0
    );
    let lease_cleared: bool =
        sqlx::query_scalar("SELECT lease_expires_at IS NULL FROM olympus.step WHERE id=$1")
            .bind(claim.step_id.0)
            .fetch_one(&db.admin)
            .await
            .expect("test operation succeeds");
    assert!(lease_cleared);
}

#[tokio::test]
async fn timer_survives_restart_and_fires_once() {
    use olympus_postgres::{workflow::signals::BeginWait, workflow::signals::begin_wait};
    let (db, clock, _, run) = signal_fixture(true, true).await;
    let pinned: (Uuid, i32) = sqlx::query_as(
        "SELECT workflow_revision_id,semantics_version FROM olympus.run WHERE id=$1",
    )
    .bind(run.0)
    .fetch_one(&db.admin)
    .await
    .expect("test operation succeeds");
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    assert!(matches!(
        begin_wait(&mut conn, &clock, &claim)
            .await
            .expect("test operation succeeds"),
        BeginWait::Waiting
    ));
    drop(conn);
    let app_url = db.url_for("olympus_app", &db.name);
    db.app.close().await;
    db.migrator.close().await;
    db.admin.close().await;
    let app = sqlx::PgPool::connect(&app_url)
        .await
        .expect("test operation succeeds");
    clock.advance(Duration::milliseconds(999));
    assert!(
        fire_due(&app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    clock.advance(Duration::milliseconds(1));
    let fired = fire_due(&app, &clock, 100)
        .await
        .expect("test operation succeeds");
    assert_eq!(fired.len(), 1);
    assert!(matches!(fired[0].outcome, TimerOutcome::Settled));
    assert!(
        fire_due(&app, &clock, 100)
            .await
            .expect("test operation succeeds")
            .is_empty()
    );
    let state: (String,String) = sqlx::query_as("SELECT s.status::text,d.status::text FROM olympus.step s JOIN olympus.step d ON d.run_id=s.run_id AND d.node_key='deploy' WHERE s.id=$1").bind(claim.step_id.0).fetch_one(&app).await.expect("test operation succeeds");
    assert_eq!((state.0.as_str(), state.1.as_str()), ("succeeded", "ready"));
    let actual: (Uuid, i32) = sqlx::query_as(
        "SELECT workflow_revision_id,semantics_version FROM olympus.run WHERE id=$1",
    )
    .bind(run.0)
    .fetch_one(&app)
    .await
    .expect("test operation succeeds");
    assert_eq!(actual, pinned);
    app.close().await;
}

#[tokio::test]
async fn cancel_preserves_completed_evidence() {
    use olympus_domain::{domain::actor::Actor, ids::ArtifactId, ids::MemberId};
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::ClaimRef, storage::claims::claim_next,
        workflow::cancel::cancel_run, workflow::receipts::ArtifactRef,
        workflow::receipts::StepReceipt, workflow::receipts::StepResult,
        workflow::receipts::commit_result, workflow::signals::NewSignal,
        workflow::signals::SignalKind, workflow::signals::begin_wait,
        workflow::signals::record_signal,
    };
    use olympus_testkit::new_id;
    let (db, clock, project, run) = signal_fixture(false, false).await;
    let work = claim_next(&db.app, &clock, "agent", &ClaimConfig::default())
        .await
        .expect("test operation succeeds")
        .expect("test operation succeeds");
    let evidence_id = ArtifactId(new_id());
    sqlx::query("INSERT INTO olympus.artifact (id,project_id,run_id,step_id,name,media_type,size_bytes,sha256,storage_key,created_by,created_at) SELECT $1,project_id,run_id,id,'evidence','text/plain',0,decode(repeat('00',32),'hex'),'projects/'||project_id::text||'/artifacts/'||$1::text,'fixture',now() FROM olympus.step WHERE id=$2")
        .bind(evidence_id.0)
        .bind(work.step_id.0)
        .execute(&db.admin)
        .await
        .expect("artifact fixture row inserts");
    let receipt = StepReceipt {
        claim: ClaimRef {
            step_id: work.step_id,
            fencing_token: work.fencing_token,
        },
        result: StepResult::Succeeded,
        artifacts: vec![ArtifactRef {
            artifact_id: evidence_id,
            name: "evidence".into(),
        }],
        detail: serde_json::json!({"value":"kept"}),
    };
    commit_result(&db.app, &clock, &Actor::System, receipt)
        .await
        .expect("test operation succeeds");
    sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,'fixture','info','keep',$5)").bind(new_id()).bind(project.0).bind(run.0).bind(work.step_id.0).bind(clock.now()).execute(&db.admin).await.expect("test operation succeeds");
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("test operation succeeds");
    begin_wait(&mut conn, &clock, &claim)
        .await
        .expect("test operation succeeds");
    drop(conn);
    record_signal(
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
            payload: serde_json::json!({"decision":"approved"}),
        },
    )
    .await
    .expect("test operation succeeds");
    let queries = [
        "SELECT to_jsonb(t) FROM olympus.step_receipt t WHERE run_id=$1",
        "SELECT to_jsonb(t) FROM olympus.step_receipt_artifact t WHERE receipt_id IN (SELECT id FROM olympus.step_receipt WHERE run_id=$1)",
        "SELECT to_jsonb(t) FROM olympus.finding t WHERE run_id=$1",
        "SELECT to_jsonb(t) FROM olympus.approval t WHERE run_id=$1",
        "SELECT to_jsonb(t) FROM olympus.execution_history t WHERE run_id=$1",
    ];
    let mut before = Vec::new();
    for query in queries {
        let rows: Vec<serde_json::Value> = sqlx::query_scalar(query)
            .bind(run.0)
            .fetch_all(&db.admin)
            .await
            .expect("test operation succeeds");
        assert!(
            !rows.is_empty(),
            "fixture must include evidence for {query}"
        );
        before.push(rows);
    }
    cancel_run(&db.app, &clock, run, &Actor::System, "stop")
        .await
        .expect("test operation succeeds");
    for (query, expected) in queries.into_iter().zip(before) {
        let after: Vec<serde_json::Value> = sqlx::query_scalar(query)
            .bind(run.0)
            .fetch_all(&db.admin)
            .await
            .expect("test operation succeeds");
        for row in expected {
            assert!(
                after.contains(&row),
                "existing evidence changed or disappeared: {query}"
            );
        }
    }
}

async fn fail_claim(
    db: &TestDb,
    clock: &ManualClock,
    claim: olympus_postgres::storage::claims::Claim,
    class: olympus_postgres::workflow::receipts::FailureClass,
) {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        storage::claims::ClaimRef, workflow::receipts::StepReceipt, workflow::receipts::StepResult,
        workflow::receipts::commit_result,
    };
    commit_result(
        &db.app,
        clock,
        &Actor::System,
        StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result: StepResult::Failed {
                class,
                message: "fixture failure".into(),
            },
            artifacts: vec![],
            detail: serde_json::json!({}),
        },
    )
    .await
    .expect("record failure");
}

#[tokio::test]
async fn transient_failure_retries_then_hits_attempt_ceiling() {
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next, workflow::receipts::FailureClass,
    };
    let (db, clock, _, run) = signal_fixture(false, false).await;
    let cfg = ClaimConfig::default();
    for (attempt, delay) in [(1, 5_000), (2, 10_000)] {
        let claim = claim_next(&db.app, &clock, "retry", &cfg)
            .await
            .expect("claim")
            .expect("available step");
        assert_eq!(claim.attempt_no, attempt);
        fail_claim(&db, &clock, claim, FailureClass::Transient).await;
        assert!(
            claim_next(&db.app, &clock, "retry", &cfg)
                .await
                .expect("claim")
                .is_none()
        );
        clock.advance(Duration::milliseconds(delay - 1));
        assert!(
            claim_next(&db.app, &clock, "retry", &cfg)
                .await
                .expect("claim")
                .is_none()
        );
        clock.advance(Duration::milliseconds(1));
    }
    let claim = claim_next(&db.app, &clock, "retry", &cfg)
        .await
        .expect("claim")
        .expect("third attempt");
    assert_eq!(claim.attempt_no, 3);
    fail_claim(&db, &clock, claim, FailureClass::Transient).await;
    let state: (String,String,i64) = sqlx::query_as("SELECT r.status::text,s.status::text,(SELECT count(*) FROM olympus.finding WHERE run_id=r.id AND kind='attempt_ceiling') FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id AND s.node_key='context' WHERE r.id=$1").bind(run.0).fetch_one(&db.admin).await.expect("state");
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2),
        ("failed", "failed", 1)
    );
}

#[tokio::test]
async fn quota_failure_parks_then_timer_resumes_run() {
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next, workflow::receipts::FailureClass,
    };
    let (db, clock, _, run) = signal_fixture(false, false).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "retry", &cfg)
        .await
        .expect("claim")
        .expect("step");
    fail_claim(&db, &clock, claim, FailureClass::QuotaExhausted).await;
    let state: (String,String,i64) = sqlx::query_as("SELECT r.status::text,s.status::text,(SELECT count(*) FROM olympus.finding WHERE run_id=r.id AND kind='quota_parked') FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id AND s.node_key='context' WHERE r.id=$1").bind(run.0).fetch_one(&db.admin).await.expect("parked state");
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2),
        ("blocked", "blocked", 1)
    );
    clock.advance(Duration::milliseconds(899_999));
    assert!(
        fire_due(&db.app, &clock, 100)
            .await
            .expect("timer tick")
            .is_empty()
    );
    clock.advance(Duration::milliseconds(1));
    assert_eq!(
        fire_due(&db.app, &clock, 100)
            .await
            .expect("timer tick")
            .len(),
        1
    );
    assert!(
        claim_next(&db.app, &clock, "retry", &cfg)
            .await
            .expect("claim")
            .is_some()
    );
    let status: String = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1")
        .bind(run.0)
        .fetch_one(&db.admin)
        .await
        .expect("run");
    assert_eq!(status, "running");
}

#[tokio::test]
async fn auth_expired_resumes_only_by_owner() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next,
        workflow::receipts::FailureClass, workflow::retry::resume_parked_run,
    };
    use olympus_testkit::new_id;
    let (db, clock, _, run) = signal_fixture(false, false).await;
    let cfg = ClaimConfig::default();
    let claim = claim_next(&db.app, &clock, "retry", &cfg)
        .await
        .expect("claim")
        .expect("step");
    fail_claim(&db, &clock, claim, FailureClass::AuthExpired).await;
    let timers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.timer WHERE run_id=$1 AND state='pending'",
    )
    .bind(run.0)
    .fetch_one(&db.admin)
    .await
    .expect("timers");
    assert_eq!(timers, 0);
    assert!(
        resume_parked_run(&db.app, &clock, run, &Actor::System)
            .await
            .is_err()
    );
    resume_parked_run(&db.app, &clock, run, &Actor::Owner(MemberId(new_id())))
        .await
        .expect("owner resumes");
    assert!(
        claim_next(&db.app, &clock, "retry", &cfg)
            .await
            .expect("claim")
            .is_some()
    );
}

#[tokio::test]
async fn reclaim_at_ceiling_fails_step() {
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next, storage::claims::reclaim_expired,
    };
    let (db, clock, _, run) = signal_fixture(false, false).await;
    sqlx::query("UPDATE olympus.step SET max_attempts=1 WHERE run_id=$1 AND node_key='context'")
        .bind(run.0)
        .execute(&db.admin)
        .await
        .expect("set ceiling");
    let cfg = ClaimConfig::default();
    claim_next(&db.app, &clock, "retry", &cfg)
        .await
        .expect("claim")
        .expect("step");
    clock.advance(Duration::milliseconds(cfg.lease_ms + 1));
    reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .expect("reclaim");
    let state: (String,String,i64) = sqlx::query_as("SELECT r.status::text,s.status::text,(SELECT count(*) FROM olympus.finding WHERE run_id=r.id AND kind='attempt_ceiling') FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id AND s.node_key='context' WHERE r.id=$1").bind(run.0).fetch_one(&db.admin).await.expect("state");
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2),
        ("failed", "failed", 1)
    );
}

#[tokio::test]
async fn early_approval_before_human_step() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::{
        workflow::signals::BeginWait, workflow::signals::NewSignal, workflow::signals::SignalKind,
        workflow::signals::SignalOutcome, workflow::signals::begin_wait,
        workflow::signals::record_signal,
    };
    use olympus_testkit::new_id;
    let (db, clock, project, run) = signal_fixture(false, false).await;
    let signal = NewSignal {
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "decision".into(),
        kind: SignalKind::Approval,
        source: Actor::Owner(MemberId(new_id())),
        payload: serde_json::json!({"decision":"approved"}),
    };
    let id = match record_signal(&db.app, &clock, signal)
        .await
        .expect("record early approval")
    {
        SignalOutcome::Recorded {
            signal_id,
            consumed: false,
        } => signal_id,
        other => panic!("expected early approval, got {other:?}"),
    };
    let claim = claim_approval(&db, &clock, run).await;
    let mut conn = db.app.acquire().await.expect("connection");
    assert!(
        matches!(begin_wait(&mut conn, &clock, &claim).await.expect("begin wait"), BeginWait::Consumed { signal_id, .. } if signal_id == id)
    );
    let state: (String, i64, i64) = sqlx::query_as("SELECT s.status::text,(SELECT count(*) FROM olympus.approval WHERE step_id=s.id AND signal_id=$2),(SELECT count(*) FROM olympus.timer WHERE step_id=s.id AND state='pending') FROM olympus.step s WHERE id=$1").bind(claim.step_id.0).bind(id.0).fetch_one(&db.admin).await.expect("approval state");
    assert_eq!((state.0.as_str(), state.1, state.2), ("succeeded", 1, 0));
}

#[tokio::test]
async fn rejected_approval_blocks_run_and_callback_failure_fails_step() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::{
        workflow::signals::NewSignal, workflow::signals::SignalKind, workflow::signals::begin_wait,
        workflow::signals::record_signal,
    };
    use olympus_testkit::new_id;
    for is_wait in [false, true] {
        let (db, clock, project, run) = signal_fixture(is_wait, false).await;
        let claim = claim_approval(&db, &clock, run).await;
        let mut conn = db.app.acquire().await.expect("connection");
        begin_wait(&mut conn, &clock, &claim)
            .await
            .expect("begin wait");
        drop(conn);
        let signal = NewSignal {
            project_id: project,
            run_id: run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: if is_wait { "ci-result" } else { "decision" }.into(),
            kind: if is_wait {
                SignalKind::Callback
            } else {
                SignalKind::Approval
            },
            source: if is_wait {
                Actor::Machine("github".into())
            } else {
                Actor::Owner(MemberId(new_id()))
            },
            payload: if is_wait {
                serde_json::json!({"status":"failure"})
            } else {
                serde_json::json!({"decision":"rejected"})
            },
        };
        record_signal(&db.app, &clock, signal)
            .await
            .expect("record signal");
        let state: (String,String,String) = sqlx::query_as("SELECT r.status::text,s.status::text,d.status::text FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id AND s.node_key='approval' JOIN olympus.step d ON d.run_id=r.id AND d.node_key='deploy' WHERE r.id=$1").bind(run.0).fetch_one(&db.admin).await.expect("run state");
        let expected = if is_wait {
            ("failed", "failed", "pending")
        } else {
            ("blocked", "rejected", "pending")
        };
        assert_eq!(
            (state.0.as_str(), state.1.as_str(), state.2.as_str()),
            expected
        );
        if !is_wait {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM olympus.approval WHERE step_id=$1 AND decision='rejected'",
            )
            .bind(claim.step_id.0)
            .fetch_one(&db.admin)
            .await
            .expect("approval count");
            assert_eq!(count, 1);
        }
    }
}

#[tokio::test]
async fn oversized_payload_is_rejected_without_signal_row() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        workflow::signals::NewSignal, workflow::signals::SignalError,
        workflow::signals::SignalKind, workflow::signals::record_signal,
    };
    let (db, clock, project, run) = signal_fixture(true, false).await;
    let payload = serde_json::Value::String("x".repeat(65_535));
    assert_eq!(
        serde_json::to_vec(&payload).expect("serialize").len(),
        65_537
    );
    let signal = NewSignal {
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "ci-result".into(),
        kind: SignalKind::Callback,
        source: Actor::Machine("github".into()),
        payload,
    };
    assert!(matches!(
        record_signal(&db.app, &clock, signal).await,
        Err(SignalError::PayloadTooLarge)
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.signal")
        .fetch_one(&db.admin)
        .await
        .expect("signal count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn signal_row_is_keyed_by_run_node_iteration_correlation() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        workflow::signals::NewSignal, workflow::signals::SignalKind,
        workflow::signals::record_signal,
    };
    let (db, clock, project, run) = signal_fixture(true, false).await;
    record_signal(
        &db.app,
        &clock,
        NewSignal {
            project_id: project,
            run_id: run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: "ci-result".into(),
            kind: SignalKind::Callback,
            source: Actor::Machine("github".into()),
            payload: serde_json::json!({}),
        },
    )
    .await
    .expect("record signal");
    let err = sqlx::query("INSERT INTO olympus.signal (id, project_id, run_id, node_key, iteration, correlation_id, kind, source, payload, payload_sha256, received_at) SELECT $1, project_id, run_id, node_key, iteration, correlation_id, kind, source, payload, payload_sha256, received_at FROM olympus.signal WHERE run_id=$2").bind(new_id()).bind(run.0).execute(&db.admin).await.expect_err("duplicate key must fail");
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23505")
    );
}

#[tokio::test]
async fn callback_and_approval_sources_are_authorized() {
    use olympus_domain::{domain::actor::Actor, ids::MemberId};
    use olympus_postgres::{
        workflow::signals::NewSignal, workflow::signals::RejectReason,
        workflow::signals::SignalError, workflow::signals::SignalKind,
        workflow::signals::SignalOutcome, workflow::signals::record_signal,
    };
    use olympus_testkit::new_id;
    let (db, clock, project, run) = signal_fixture(true, false).await;
    for source in [Actor::Owner(MemberId(new_id())), Actor::System] {
        let signal = NewSignal {
            project_id: project,
            run_id: run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: "ci-result".into(),
            kind: SignalKind::Callback,
            source,
            payload: serde_json::json!({}),
        };
        assert!(matches!(
            record_signal(&db.app, &clock, signal).await,
            Err(SignalError::Rejected(RejectReason::SourceNotPermitted))
        ));
    }
    let accepted = NewSignal {
        project_id: project,
        run_id: run,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "ci-result".into(),
        kind: SignalKind::Callback,
        source: Actor::Machine("github-oidc:org/repo".into()),
        payload: serde_json::json!({}),
    };
    assert!(matches!(
        record_signal(&db.app, &clock, accepted)
            .await
            .expect("machine callback"),
        SignalOutcome::Recorded {
            consumed: false,
            ..
        }
    ));
    let (db2, clock2, project2, run2) = signal_fixture(false, false).await;
    let signal = NewSignal {
        project_id: project2,
        run_id: run2,
        node_key: "approval".into(),
        iteration: None,
        correlation_id: "decision".into(),
        kind: SignalKind::Approval,
        source: Actor::Machine("github".into()),
        payload: serde_json::json!({"decision":"approved"}),
    };
    assert!(matches!(
        record_signal(&db2.app, &clock2, signal).await,
        Err(SignalError::Rejected(RejectReason::SourceNotPermitted))
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.audit_event WHERE event_name='signal.signal.rejected' AND payload->>'reason'='source_not_permitted'").fetch_one(&db.admin).await.expect("audit count");
    assert_eq!(count, 2);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.audit_event WHERE event_name='signal.signal.rejected' AND payload->>'reason'='source_not_permitted'").fetch_one(&db2.admin).await.expect("audit count");
    assert_eq!(count, 1);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.signal")
        .fetch_one(&db2.admin)
        .await
        .expect("signal count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn cancellation_covers_unstarted_steps_and_finishes_after_claimed_result() {
    use olympus_domain::{domain::actor::Actor, domain::status::RunStatus};
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::ClaimRef, storage::claims::claim_next,
        workflow::cancel::CancelOutcome, workflow::cancel::cancel_run,
        workflow::receipts::CommitOutcome, workflow::receipts::StepReceipt,
        workflow::receipts::StepResult, workflow::receipts::commit_result,
    };
    let (db, clock, _, run) = signal_fixture(false, false).await;
    let claim = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .expect("claim")
        .expect("step");
    sqlx::query("UPDATE olympus.step SET status=CASE node_key WHEN 'analysis' THEN 'ready'::olympus.step_status WHEN 'developer' THEN 'waiting'::olympus.step_status WHEN 'qa' THEN 'blocked'::olympus.step_status ELSE status END WHERE run_id=$1").bind(run.0).execute(&db.admin).await.expect("set statuses");
    assert!(matches!(
        cancel_run(&db.app, &clock, run, &Actor::System, "stop")
            .await
            .expect("cancel"),
        CancelOutcome::Requested { cancelling: true }
    ));
    assert!(matches!(
        cancel_run(&db.app, &clock, run, &Actor::System, "again")
            .await
            .expect("repeat cancel"),
        CancelOutcome::AlreadyRequested
    ));
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.step WHERE run_id=$1 AND id<>$2 AND status<>'cancelled'",
    )
    .bind(run.0)
    .bind(claim.step_id.0)
    .fetch_one(&db.admin)
    .await
    .expect("remaining status");
    assert_eq!(left, 0);
    let receipt = StepReceipt {
        claim: ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        },
        result: StepResult::Succeeded,
        artifacts: vec![],
        detail: serde_json::json!({}),
    };
    assert!(matches!(
        commit_result(&db.app, &clock, &Actor::System, receipt)
            .await
            .expect("complete claimed work"),
        CommitOutcome::Committed {
            run_status: RunStatus::Cancelled,
            ..
        }
    ));
    let state: (String,String,i64) = sqlx::query_as("SELECT r.status::text,s.status::text,(SELECT count(*) FROM olympus.step_receipt WHERE step_id=s.id) FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id AND s.id=$2 WHERE r.id=$1").bind(run.0).bind(claim.step_id.0).fetch_one(&db.admin).await.expect("final state");
    assert_eq!(
        (state.0.as_str(), state.1.as_str(), state.2),
        ("cancelled", "succeeded", 1)
    );
    assert!(matches!(
        cancel_run(&db.app, &clock, run, &Actor::System, "again")
            .await
            .expect("terminal cancel"),
        CancelOutcome::AlreadyTerminal
    ));
}

#[tokio::test]
async fn cancel_deadline_makes_late_receipt_stale() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::ClaimRef, storage::claims::claim_next,
        workflow::cancel::cancel_run, workflow::cancel::enforce_deadlines,
        workflow::receipts::CommitOutcome, workflow::receipts::StepReceipt,
        workflow::receipts::StepResult, workflow::receipts::commit_result,
    };
    let (db, clock, _, run) = signal_fixture(false, false).await;
    let claim = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .expect("claim")
        .expect("step");
    cancel_run(&db.app, &clock, run, &Actor::System, "stop")
        .await
        .expect("cancel");
    clock.advance(Duration::milliseconds(60_000));
    enforce_deadlines(&db.app, &clock).await.expect("deadline");
    let receipt = StepReceipt {
        claim: ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        },
        result: StepResult::Succeeded,
        artifacts: vec![],
        detail: serde_json::json!({}),
    };
    assert!(matches!(
        commit_result(&db.app, &clock, &Actor::System, receipt)
            .await
            .expect("late result"),
        CommitOutcome::Stale
    ));
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt WHERE step_id=$1")
            .bind(claim.step_id.0)
            .fetch_one(&db.admin)
            .await
            .expect("receipt count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn cancel_before_begin_wait_never_suspends_or_schedules_timer() {
    use olympus_domain::domain::actor::Actor;
    use olympus_postgres::{
        workflow::cancel::cancel_run, workflow::cancel::enforce_deadlines,
        workflow::signals::begin_wait,
    };
    for is_wait in [false, true] {
        let (db, clock, _, run) = signal_fixture(is_wait, false).await;
        let claim = claim_approval(&db, &clock, run).await;
        cancel_run(&db.app, &clock, run, &Actor::System, "stop")
            .await
            .expect("cancel");
        let mut conn = db.app.acquire().await.expect("connection");
        let _ = begin_wait(&mut conn, &clock, &claim).await;
        drop(conn);
        let state: (String,i64) = sqlx::query_as("SELECT s.status::text,(SELECT count(*) FROM olympus.timer WHERE step_id=s.id AND state='pending') FROM olympus.step s WHERE id=$1").bind(claim.step_id.0).fetch_one(&db.admin).await.expect("state");
        assert_ne!(
            state.0, "waiting",
            "cancelling run must not gain a waiting step"
        );
        assert_eq!(state.1, 0, "cancelling run must not schedule a timer");
        clock.advance(Duration::milliseconds(60_000));
        enforce_deadlines(&db.app, &clock)
            .await
            .expect("enforce deadline");
        let state: String = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id=$1")
            .bind(run.0)
            .fetch_one(&db.admin)
            .await
            .expect("run");
        assert_eq!(state, "cancelled");
    }
}

#[tokio::test]
async fn reclaim_skips_blocked_run_before_applying_batch_limit() {
    use olympus_postgres::{
        storage::claims::ClaimConfig, storage::claims::claim_next, storage::claims::reclaim_expired,
    };
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let cfg = ClaimConfig {
        reclaim_batch: 1,
        ..ClaimConfig::default()
    };
    insert_ready_steps(&db, 1, clock.now()).await;
    let blocked = claim_next(&db.app, &clock, "first", &cfg)
        .await
        .expect("claim")
        .expect("first");
    sqlx::query("UPDATE olympus.run SET status='blocked' WHERE id=$1")
        .bind(blocked.run_id.0)
        .execute(&db.admin)
        .await
        .expect("block run");
    clock.advance(Duration::milliseconds(1));
    insert_ready_steps(&db, 1, clock.now()).await;
    let eligible = claim_next(&db.app, &clock, "second", &cfg)
        .await
        .expect("claim")
        .expect("second");
    clock.advance(Duration::milliseconds(cfg.lease_ms + 1));
    let reclaimed = reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .expect("reclaim");
    assert_eq!(reclaimed, vec![eligible.step_id]);
    let states: (String,String) = sqlx::query_as("SELECT (SELECT status::text FROM olympus.step WHERE id=$1),(SELECT status::text FROM olympus.step WHERE id=$2)").bind(blocked.step_id.0).bind(eligible.step_id.0).fetch_one(&db.admin).await.expect("states");
    assert_eq!((states.0.as_str(), states.1.as_str()), ("claimed", "ready"));
}

#[tokio::test]
async fn timer_rechecks_due_and_state_after_candidate_scan() {
    use olympus_postgres::workflow::timers::fire_due_with_scan_hook;
    use std::{sync::Arc, time::Duration as StdDuration};
    use tokio::sync::Notify;
    for change_due in [true, false] {
        let (db, clock, ids) = retry_fixture(1).await;
        let scanned = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let task_scanned = scanned.clone();
        let task_resume = resume.clone();
        let pool = db.app.clone();
        let clock = Arc::new(clock);
        let task_clock = clock.clone();
        let task = tokio::spawn(async move {
            fire_due_with_scan_hook(&pool, task_clock.as_ref(), 100, || async move {
                task_scanned.notify_one();
                task_resume.notified().await;
            })
            .await
        });
        tokio::time::timeout(StdDuration::from_secs(3), scanned.notified())
            .await
            .expect("candidate scan reached hook");
        if change_due {
            sqlx::query("UPDATE olympus.timer SET due_at=$2 WHERE id=$1")
                .bind(ids[0])
                .bind(clock.now() + Duration::seconds(60))
                .execute(&db.admin)
                .await
                .expect("postpone timer");
        } else {
            sqlx::query("UPDATE olympus.timer SET state='cancelled' WHERE id=$1")
                .bind(ids[0])
                .execute(&db.admin)
                .await
                .expect("cancel timer");
        }
        resume.notify_one();
        let fired = tokio::time::timeout(StdDuration::from_secs(3), task)
            .await
            .expect("worker finishes")
            .expect("worker task")
            .expect("fire due");
        assert!(
            fired.is_empty(),
            "candidate changed after scan must be skipped"
        );
        let state: (String,String) = sqlx::query_as("SELECT t.state::text,s.status::text FROM olympus.timer t JOIN olympus.step s ON s.id=t.step_id WHERE t.id=$1").bind(ids[0]).fetch_one(&db.admin).await.expect("state");
        assert_eq!(
            (state.0.as_str(), state.1.as_str()),
            (if change_due { "pending" } else { "cancelled" }, "blocked")
        );
    }
}
