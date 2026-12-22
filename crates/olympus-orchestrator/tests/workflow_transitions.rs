// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
use chrono::{Duration, Utc};
use olympus_domain::domain::actor::Actor;
use olympus_postgres::{
    storage::claims::ClaimConfig, storage::claims::ClaimRef, storage::claims::claim_next,
    storage::claims::reclaim_expired, workflow::receipts::ArtifactRef,
    workflow::receipts::CommitError, workflow::receipts::CommitFailpoint,
    workflow::receipts::CommitOutcome, workflow::receipts::StepReceipt,
    workflow::receipts::StepResult, workflow::receipts::commit_result,
    workflow::receipts::commit_result_with_failpoint,
};
use olympus_testkit::{ManualClock, TestDb};

fn receipt(claim: ClaimRef, result: StepResult) -> StepReceipt {
    StepReceipt {
        claim,
        result,
        artifacts: Vec::<ArtifactRef>::new(),
        detail: serde_json::json!({}),
    }
}

#[tokio::test]
async fn duplicate_completion_is_noop() {
    let (db, clock) = workflow_fixture().await;
    let c = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    };
    let first = commit_result(
        &db.app,
        &clock,
        &Actor::System,
        receipt(reference.clone(), StepResult::Succeeded),
    )
    .await
    .unwrap();
    let before = counts(&db).await;
    let second = commit_result(
        &db.app,
        &clock,
        &Actor::System,
        receipt(reference, StepResult::Succeeded),
    )
    .await
    .unwrap();
    let CommitOutcome::Committed { receipt_id, .. } = first else {
        panic!("first commit must succeed")
    };
    assert!(matches!(second, CommitOutcome::Duplicate { receipt_id: id } if id == receipt_id));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(counts(&db).await, before);
    let duplicates: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT run_id,node_key,iteration FROM olympus.step GROUP BY 1,2,3 HAVING count(*) > 1) d").fetch_one(&db.admin).await.unwrap();
    assert_eq!(duplicates, 0);
}

#[tokio::test]
async fn duplicate_with_different_outcome_conflicts() {
    let (db, clock) = workflow_fixture().await;
    let c = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    };
    commit_result(
        &db.app,
        &clock,
        &Actor::System,
        receipt(reference.clone(), StepResult::Succeeded),
    )
    .await
    .unwrap();
    assert!(matches!(
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(
                reference,
                StepResult::Rejected {
                    reason: "different".into()
                }
            )
        )
        .await,
        Err(CommitError::Conflict)
    ));
}

#[tokio::test]
async fn stale_receipt_is_rejected() {
    let (db, clock) = workflow_fixture().await;
    let cfg = ClaimConfig::default();
    let c = claim_next(&db.app, &clock, "worker", &cfg)
        .await
        .unwrap()
        .unwrap();
    let reference = ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    };
    clock.advance(Duration::milliseconds(30_001));
    reclaim_expired(&db.app, &clock, "reclaimer", &cfg)
        .await
        .unwrap();
    claim_next(&db.app, &clock, "other", &cfg)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(reference, StepResult::Succeeded)
        )
        .await
        .unwrap(),
        CommitOutcome::Stale
    ));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn failpoint_rolls_back_everything() {
    for failpoint in [
        CommitFailpoint::AfterReceipt,
        CommitFailpoint::AfterDependents,
        CommitFailpoint::BeforeCommit,
    ] {
        let (db, clock) = workflow_fixture().await;
        let c = claim_next(&db.app, &clock, "worker", &ClaimConfig::default())
            .await
            .unwrap()
            .unwrap();
        let reference = ClaimRef {
            step_id: c.step_id,
            fencing_token: c.fencing_token,
        };
        let before = counts(&db).await;
        let mut original = receipt(reference.clone(), StepResult::Succeeded);
        let artifact_id = olympus_domain::ids::ArtifactId(olympus_testkit::new_id());
        seed_artifact(&db, c.step_id.0, artifact_id.0, "artifact").await;
        original.artifacts = vec![ArtifactRef {
            artifact_id,
            name: "artifact".into(),
        }];
        assert!(
            commit_result_with_failpoint(&db.app, &clock, &Actor::System, original, failpoint)
                .await
                .is_err()
        );
        let state: (String, i64) =
            sqlx::query_as("SELECT status::text, fencing_token FROM olympus.step WHERE id=$1")
                .bind(c.step_id.0)
                .fetch_one(&db.admin)
                .await
                .unwrap();
        assert_eq!(state, ("claimed".into(), c.fencing_token));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
            .fetch_one(&db.admin)
            .await
            .unwrap();
        assert_eq!(count, 0);
        assert_eq!(counts(&db).await, before);
        let artifacts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt_artifact")
                .fetch_one(&db.admin)
                .await
                .unwrap();
        assert_eq!(artifacts, 0);
        let restarted = sqlx::PgPool::connect(&db.url_for("olympus_app", &db.name))
            .await
            .unwrap();
        assert_eq!(status(&db, "analysis").await, "pending");
        let mut retry = receipt(reference, StepResult::Succeeded);
        retry.artifacts = vec![ArtifactRef {
            artifact_id,
            name: "artifact".into(),
        }];
        assert!(matches!(
            commit_result(&restarted, &clock, &Actor::System, retry)
                .await
                .unwrap(),
            CommitOutcome::Committed { .. }
        ));
        assert_eq!(status(&db, "analysis").await, "ready");
        let persisted: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM olympus.step_receipt), (SELECT count(*) FROM olympus.step_receipt_artifact WHERE artifact_id=$1 AND name='artifact')").bind(artifact_id.0).fetch_one(&restarted).await.unwrap();
        assert_eq!(persisted, (1, 1));
        let events: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE event_name IN ('workflow.receipt.recorded', 'workflow.step.succeeded')").fetch_one(&db.admin).await.unwrap();
        assert_eq!(events, 2);
        assert_eq!(counts(&db).await.0, before.0);
        assert!(counts(&db).await.1 > before.1);
    }
}

async fn counts(db: &TestDb) -> (i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM olympus.step), (SELECT count(*) FROM olympus.execution_history)").fetch_one(&db.admin).await.expect("workflow fixture operation succeeds")
}

async fn workflow_fixture() -> (TestDb, ManualClock) {
    workflow_fixture_with_wait(false).await
}

async fn workflow_fixture_with_wait(wait: bool) -> (TestDb, ManualClock) {
    use olympus_domain::ids::TaskId;
    use olympus_postgres::{
        workflow::seed::create_project_with_default_workflow, workflow::start_run::RequestKey,
        workflow::start_run::StartRunCommand, workflow::start_run::start_run,
    };
    use olympus_testkit::new_id;
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let project = create_project_with_default_workflow(
        &db.app,
        &clock,
        "transition-test",
        "Test",
        &Actor::System,
    )
    .await
    .expect("workflow fixture operation succeeds");
    if wait {
        let mut graph = olympus_domain::workflow::graph::WorkflowGraph::default_graph();
        let node = graph
            .nodes
            .iter_mut()
            .find(|n| n.key == "approval")
            .expect("workflow fixture operation succeeds");
        node.kind = olympus_domain::domain::status::NodeKind::Wait;
        node.config = serde_json::json!({"delay_ms":1000});
        olympus_postgres::workflow::revisions::publish_revision(
            &db.app,
            &clock,
            project,
            "default",
            &graph,
            &Actor::System,
        )
        .await
        .expect("workflow fixture operation succeeds");
    }
    let task = TaskId(new_id());
    sqlx::query("INSERT INTO olympus.task (id, project_id, task_key, title, created_at, updated_at) VALUES ($1,$2,'T-1','Task',now(),now())").bind(task.0).bind(project.0).execute(&db.admin).await.expect("workflow fixture operation succeeds");
    let command = StartRunCommand {
        project_id: project, task_id: task, request_key: RequestKey::try_from("transition-test".to_owned()).expect("workflow fixture operation succeeds"),
        expected_task_revision: 1, workflow_key: "default".into(), expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(serde_json::json!({"schema_version":1,"roles":{}})).expect("workflow fixture operation succeeds"),
        budget: serde_json::from_value(serde_json::json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null})).expect("workflow fixture operation succeeds"),
        route: serde_json::from_value(serde_json::json!({"schema_version":1,"kind":"production_only","targets":["production"]})).expect("workflow fixture operation succeeds"), actor: Actor::System,
    };
    start_run(&db.app, &clock, command)
        .await
        .expect("workflow fixture operation succeeds");
    (db, clock)
}

async fn claim(db: &TestDb, clock: &ManualClock) -> ClaimRef {
    let c = claim_next(&db.app, clock, "test", &ClaimConfig::default())
        .await
        .expect("workflow fixture operation succeeds")
        .expect("workflow fixture operation succeeds");
    ClaimRef {
        step_id: c.step_id,
        fencing_token: c.fencing_token,
    }
}

async fn complete(db: &TestDb, clock: &ManualClock, c: ClaimRef, result: StepResult) {
    assert!(matches!(
        commit_result(&db.app, clock, &Actor::System, receipt(c, result))
            .await
            .expect("workflow fixture operation succeeds"),
        CommitOutcome::Committed { .. }
    ));
}

async fn status(db: &TestDb, key: &str) -> String {
    sqlx::query_scalar(
        "SELECT status::text FROM olympus.step WHERE node_key=$1 ORDER BY iteration DESC LIMIT 1",
    )
    .bind(key)
    .fetch_one(&db.admin)
    .await
    .expect("workflow fixture operation succeeds")
}

async fn reach_fork(db: &TestDb, clock: &ManualClock) {
    for _ in 0..2 {
        let c = claim(db, clock).await;
        complete(db, clock, c, StepResult::Succeeded).await;
    }
}

#[tokio::test]
async fn commit_writes_receipt_history_and_dependents() {
    use olympus_domain::ids::ArtifactId;
    use olympus_testkit::new_id;
    let (db, clock) = workflow_fixture().await;
    let c = claim(&db, &clock).await;
    let step_id = c.step_id.0;
    let mut r = receipt(c, StepResult::Succeeded);
    let (one, two) = (ArtifactId(new_id()), ArtifactId(new_id()));
    seed_artifact(&db, step_id, one.0, "one").await;
    seed_artifact(&db, step_id, two.0, "two").await;
    r.artifacts = vec![
        ArtifactRef {
            artifact_id: one,
            name: "one".into(),
        },
        ArtifactRef {
            artifact_id: two,
            name: "two".into(),
        },
    ];
    commit_result(&db.app, &clock, &Actor::System, r)
        .await
        .unwrap();
    let counts: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM olympus.step_receipt), (SELECT count(*) FROM olympus.step_receipt_artifact)").fetch_one(&db.admin).await.unwrap();
    assert_eq!(counts, (1, 2));
    assert_eq!(status(&db, "analysis").await, "ready");
    let history: Vec<String> = sqlx::query_scalar("SELECT event_name FROM olympus.execution_history WHERE event_name IN ('workflow.receipt.recorded','workflow.step.succeeded') ORDER BY event_name").fetch_all(&db.admin).await.unwrap();
    assert_eq!(
        history,
        ["workflow.receipt.recorded", "workflow.step.succeeded"]
    );
}

#[tokio::test]
async fn join_waits_for_both_orders() {
    for reverse in [false, true] {
        let (db, clock) = workflow_fixture().await;
        reach_fork(&db, &clock).await;
        let first = claim(&db, &clock).await;
        let second = claim(&db, &clock).await;
        let (first, second) = if reverse {
            (second, first)
        } else {
            (first, second)
        };
        complete(&db, &clock, first, StepResult::Succeeded).await;
        assert_eq!(status(&db, "join_dev_qa").await, "pending");
        complete(&db, &clock, second, StepResult::Succeeded).await;
        assert_eq!(status(&db, "join_dev_qa").await, "ready");
    }
}

#[tokio::test]
async fn join_does_not_advance_when_one_branch_fails() {
    use olympus_postgres::workflow::receipts::FailureClass;
    let (db, clock) = workflow_fixture().await;
    reach_fork(&db, &clock).await;
    let c = claim(&db, &clock).await;
    complete(
        &db,
        &clock,
        c,
        StepResult::Failed {
            class: FailureClass::Permanent,
            message: "failed".into(),
        },
    )
    .await;
    for key in [
        "join_dev_qa",
        "oracle_review",
        "oracle_gate",
        "ci",
        "approval",
        "deploy",
    ] {
        assert_eq!(status(&db, key).await, "pending");
    }
    let state: String = sqlx::query_scalar("SELECT status::text FROM olympus.run")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(state, "failed");
    let operations: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.operation")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(operations, 0);
}

async fn advance_to_gate(db: &TestDb, clock: &ManualClock) {
    reach_fork(db, clock).await;
    for _ in 0..4 {
        let c = claim(db, clock).await;
        complete(db, clock, c, StepResult::Succeeded).await;
    }
}

#[tokio::test]
async fn rework_limit_blocks_run() {
    let (db, clock) = workflow_fixture().await;
    advance_to_gate(&db, &clock).await;
    for iteration in 0..=3 {
        let c = claim(&db, &clock).await;
        complete(
            &db,
            &clock,
            c,
            StepResult::GateFailed {
                reason: "rework".into(),
            },
        )
        .await;
        if iteration < 3 {
            let gate: String = sqlx::query_scalar("SELECT status::text FROM olympus.step WHERE node_key='oracle_gate' AND iteration=$1").bind(iteration).fetch_one(&db.admin).await.unwrap();
            assert_eq!(gate, "rejected");
            for key in ["qa", "context"] {
                let entries: (i64, String) = sqlx::query_as(
                    "SELECT count(*), min(status::text) FROM olympus.step WHERE node_key=$1",
                )
                .bind(key)
                .fetch_one(&db.admin)
                .await
                .unwrap();
                assert_eq!(entries, (1, "succeeded".into()));
            }
            let payloads: Vec<serde_json::Value> = sqlx::query_scalar("SELECT payload FROM olympus.execution_history WHERE event_name='workflow.rework.started' ORDER BY seq").fetch_all(&db.admin).await.unwrap();
            assert_eq!(payloads.len(), (iteration + 1) as usize);
            assert_eq!(
                payloads[iteration as usize],
                serde_json::json!({"schema_version":1,"gate":"oracle_gate","target":"developer","iteration":iteration+1})
            );
            let rows: Vec<(String, String)> = sqlx::query_as("SELECT node_key, status::text FROM olympus.step WHERE iteration=$1 ORDER BY node_key").bind(iteration + 1).fetch_all(&db.admin).await.unwrap();
            assert_eq!(
                rows,
                vec![
                    ("developer".into(), "ready".into()),
                    ("join_dev_qa".into(), "pending".into()),
                    ("oracle_gate".into(), "pending".into()),
                    ("oracle_review".into(), "pending".into())
                ]
            );
            for _ in 0..3 {
                let c = claim(&db, &clock).await;
                complete(&db, &clock, c, StepResult::Succeeded).await;
            }
        }
    }
    let state: (String, Option<String>) =
        sqlx::query_as("SELECT status::text, status_reason FROM olympus.run")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(
        state,
        ("blocked".into(), Some("rework_limit_reached".into()))
    );
    let findings: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.finding WHERE kind='rework_limit_reached'",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(findings, 1);
    let extra: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step WHERE iteration=4")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(extra, 0);
    let events: Vec<String> =
        sqlx::query_scalar("SELECT event_name FROM olympus.execution_history ORDER BY seq")
            .fetch_all(&db.admin)
            .await
            .unwrap();
    println!("rework history: {}", events.join(" -> "));
}

#[tokio::test]
async fn rejected_branch_stays_visible_without_operation() {
    let (db, clock) = workflow_fixture().await;
    reach_fork(&db, &clock).await;
    for _ in 0..3 {
        let c = claim(&db, &clock).await;
        complete(&db, &clock, c, StepResult::Succeeded).await;
    }
    let c = claim(&db, &clock).await;
    complete(
        &db,
        &clock,
        c,
        StepResult::Rejected {
            reason: "review".into(),
        },
    )
    .await;
    for key in ["ci", "approval", "deploy"] {
        assert_eq!(status(&db, key).await, "pending");
    }
    let state: String = sqlx::query_scalar("SELECT status::text FROM olympus.run")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(state, "blocked");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.operation")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn commit_on_non_running_run_creates_no_follow_on() {
    let (db, clock) = workflow_fixture().await;
    let c = claim(&db, &clock).await;
    sqlx::query("UPDATE olympus.run SET status='cancelling'")
        .execute(&db.admin)
        .await
        .unwrap();
    complete(&db, &clock, c, StepResult::Succeeded).await;
    assert_eq!(status(&db, "analysis").await, "pending");
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(receipts, 1);
}

#[tokio::test]
async fn run_succeeds_when_every_node_succeeded() {
    let (db, clock) = workflow_fixture().await;
    advance_to_gate(&db, &clock).await;
    let c = claim(&db, &clock).await;
    complete(&db, &clock, c, StepResult::GatePassed).await;
    for _ in 0..3 {
        let c = claim(&db, &clock).await;
        complete(&db, &clock, c, StepResult::Succeeded).await;
    }
    let state: (String, bool) =
        sqlx::query_as("SELECT status::text, finished_at IS NOT NULL FROM olympus.run")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(state, ("succeeded".into(), true));
}

#[tokio::test]
async fn concurrent_duplicate_completion() {
    let (db, clock) = workflow_fixture().await;
    let reference = claim(&db, &clock).await;
    let clock = std::sync::Arc::new(clock);
    let mut tasks = Vec::new();
    for _ in 0..6 {
        let pool = db.app.clone();
        let clock = clock.clone();
        let reference = reference.clone();
        tasks.push(tokio::spawn(async move {
            commit_result(
                &pool,
                clock.as_ref(),
                &Actor::System,
                receipt(reference, StepResult::Succeeded),
            )
            .await
            .unwrap()
        }));
    }
    let mut committed = 0;
    let mut duplicate = 0;
    for task in tasks {
        match task.await.unwrap() {
            CommitOutcome::Committed { .. } => committed += 1,
            CommitOutcome::Duplicate { .. } => duplicate += 1,
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
    assert_eq!((committed, duplicate), (1, 5));
    assert_eq!(status(&db, "analysis").await, "ready");
}

#[tokio::test]
async fn dispatcher_reserves_operation_once() {
    use olympus_domain::{
        domain::status::NodeKind, domain::status::StepStatus, ids::ProjectId, ids::RunId,
        ids::StepId,
    };
    use olympus_orchestrator::{
        dispatch::{DispatchOutcome, Dispatcher, StepExecutor, StepReceiptBody},
        queue::QueueWorker,
    };
    use olympus_postgres::{workflow::operations::reserve, workflow::transitions::StepRow};
    use std::sync::Arc;
    struct Executor;
    #[async_trait::async_trait]
    impl StepExecutor for Executor {
        async fn execute(&self, _: &olympus_postgres::storage::claims::Claim) -> StepReceiptBody {
            StepReceiptBody {
                result: StepResult::Succeeded,
                artifacts: vec![],
                detail: serde_json::json!({}),
            }
        }
    }
    let (db, clock) = workflow_fixture().await;
    advance_to_gate(&db, &clock).await;
    let gate = claim(&db, &clock).await;
    complete(&db, &clock, gate, StepResult::GatePassed).await;
    let row: (uuid::Uuid, uuid::Uuid, uuid::Uuid, i64, i32, i32, chrono::DateTime<Utc>) = sqlx::query_as("SELECT id, project_id, run_id, fencing_token, attempt_count, max_attempts, available_at FROM olympus.step WHERE node_key='ci'").fetch_one(&db.admin).await.unwrap();
    let step = StepRow {
        id: StepId(row.0),
        project_id: ProjectId(row.1),
        run_id: RunId(row.2),
        node_key: "ci".into(),
        node_kind: NodeKind::Operation,
        iteration: 0,
        status: StepStatus::Ready,
        fencing_token: row.3,
        attempt_count: row.4,
        max_attempts: row.5,
        available_at: row.6,
    };
    let mut conn = db.app.acquire().await.unwrap();
    let one = reserve(&mut conn, &clock, &step, "ci", serde_json::json!({}))
        .await
        .unwrap();
    let two = reserve(&mut conn, &clock, &step, "ci", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(one.id, two.id);
    let exec = Arc::new(olympus_postgres::PgExecution::new(
        db.app.clone(),
        Arc::new(clock),
    ));
    let dispatcher = Dispatcher {
        queue: QueueWorker {
            queue: exec.clone(),
            worker_id: "dispatcher".into(),
            cfg: ClaimConfig::default(),
        },
        engine: exec,
        executor: Arc::new(Executor),
    };
    assert!(matches!(
        dispatcher.run_once().await.unwrap(),
        DispatchOutcome::Completed(CommitOutcome::Committed { .. })
    ));
    let state: (i64, String) =
        sqlx::query_as("SELECT count(*), min(state::text) FROM olympus.operation")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(state, (1, "confirmed".into()));
}

struct CountingExecutor {
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    fail: bool,
}
#[async_trait::async_trait]
impl olympus_orchestrator::dispatch::StepExecutor for CountingExecutor {
    async fn execute(
        &self,
        _: &olympus_postgres::storage::claims::Claim,
    ) -> olympus_orchestrator::dispatch::StepReceiptBody {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let result = if self.fail {
            StepResult::Failed {
                class: olympus_postgres::workflow::receipts::FailureClass::Permanent,
                message: "failed".into(),
            }
        } else {
            StepResult::Succeeded
        };
        olympus_orchestrator::dispatch::StepReceiptBody {
            result,
            artifacts: vec![],
            detail: serde_json::json!({}),
        }
    }
}

fn dispatcher(
    db: &TestDb,
    clock: ManualClock,
    calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    fail: bool,
) -> olympus_orchestrator::dispatch::Dispatcher {
    use std::sync::Arc;
    let exec = Arc::new(olympus_postgres::PgExecution::new(
        db.app.clone(),
        Arc::new(clock),
    ));
    olympus_orchestrator::dispatch::Dispatcher {
        queue: olympus_orchestrator::queue::QueueWorker {
            queue: exec.clone(),
            worker_id: "dispatcher".into(),
            cfg: ClaimConfig::default(),
        },
        engine: exec,
        executor: Arc::new(CountingExecutor { calls, fail }),
    }
}

#[tokio::test]
async fn dispatcher_completes_join_without_executor() {
    let (db, clock) = workflow_fixture().await;
    reach_fork(&db, &clock).await;
    for _ in 0..2 {
        let c = claim(&db, &clock).await;
        complete(&db, &clock, c, StepResult::Succeeded).await;
    }
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    dispatcher(&db, clock, calls.clone(), false)
        .run_once()
        .await
        .unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(status(&db, "join_dev_qa").await, "succeeded");
    assert_eq!(status(&db, "oracle_review").await, "ready");
}

#[tokio::test]
async fn dispatcher_suspends_human_wait() {
    let (db, clock) = workflow_fixture().await;
    advance_to_gate(&db, &clock).await;
    let c = claim(&db, &clock).await;
    complete(&db, &clock, c, StepResult::GatePassed).await;
    let c = claim(&db, &clock).await;
    complete(&db, &clock, c, StepResult::Succeeded).await;
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    dispatcher(&db, clock, calls.clone(), false)
        .run_once()
        .await
        .unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(status(&db, "approval").await, "waiting");
    let (attempt, lease_cleared): (String, bool) = sqlx::query_as("SELECT a.status::text,s.lease_expires_at IS NULL FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id WHERE s.node_key='approval'").fetch_one(&db.admin).await.unwrap();
    assert_eq!(attempt, "suspended");
    assert!(lease_cleared);
    assert_eq!(status(&db, "deploy").await, "pending");
}

#[tokio::test]
async fn dispatcher_marks_failed_operation() {
    let (db, clock) = workflow_fixture().await;
    advance_to_gate(&db, &clock).await;
    let c = claim(&db, &clock).await;
    complete(&db, &clock, c, StepResult::GatePassed).await;
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    dispatcher(&db, clock, calls.clone(), true)
        .run_once()
        .await
        .unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    let state: String = sqlx::query_scalar("SELECT state::text FROM olympus.operation")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(state, "failed");
    assert_eq!(status(&db, "approval").await, "pending");
}

#[tokio::test]
async fn dispatcher_suspends_timer_wait() {
    let (db, clock) = workflow_fixture_with_wait(true).await;
    advance_to_gate(&db, &clock).await;
    let c = claim(&db, &clock).await;
    complete(&db, &clock, c, StepResult::GatePassed).await;
    let c = claim(&db, &clock).await;
    complete(&db, &clock, c, StepResult::Succeeded).await;
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    dispatcher(&db, clock, calls.clone(), false)
        .run_once()
        .await
        .unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(status(&db, "approval").await, "waiting");
    let (attempt, lease_cleared): (String, bool) = sqlx::query_as("SELECT a.status::text,s.lease_expires_at IS NULL FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id WHERE s.node_key='approval'").fetch_one(&db.admin).await.unwrap();
    assert_eq!(attempt, "suspended");
    assert!(lease_cleared);
    assert_eq!(status(&db, "deploy").await, "pending");
    let timers: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.timer WHERE kind='wake' AND state='pending'",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(timers, 1);
}

#[tokio::test]
async fn publish_rejects_invalid_graph_without_writes() {
    use olympus_domain::workflow::graph::WorkflowGraph;
    use olympus_postgres::{
        workflow::revisions::RevisionError, workflow::revisions::publish_revision,
    };
    let (db, clock) = workflow_fixture().await;
    let project: uuid::Uuid = sqlx::query_scalar("SELECT id FROM olympus.project")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    let mut graph = WorkflowGraph::default_graph();
    graph.nodes.push(graph.nodes[0].clone());
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.workflow_revision")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert!(
        matches!(publish_revision(&db.app, &clock, olympus_domain::ids::ProjectId(project), "invalid", &graph, &Actor::System).await, Err(RevisionError::InvalidGraph(messages)) if !messages.is_empty())
    );
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.workflow_revision")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(before, after);
}

#[tokio::test]
async fn expired_reclaim_and_commit_do_not_deadlock() {
    use std::{sync::Arc, time::Duration as StdDuration};
    let (db, clock) = workflow_fixture().await;
    let c = claim(&db, &clock).await;
    clock.advance(Duration::milliseconds(30_001));
    // Hold the run until an actual database waiter appears, ensuring both
    // transactions overlap while exercising the same expired claim.
    let mut blocker = db.admin.begin().await.unwrap();
    sqlx::query("SELECT id FROM olympus.run WHERE id=(SELECT run_id FROM olympus.step WHERE id=$1) FOR UPDATE")
        .bind(c.step_id.0)
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    let clock = Arc::new(clock);
    let barrier = Arc::new(tokio::sync::Barrier::new(3));
    let reclaim = {
        let pool = db.app.clone();
        let clock = clock.clone();
        let barrier = barrier.clone();
        tokio::spawn(async move {
            barrier.wait().await;
            reclaim_expired(&pool, clock.as_ref(), "reclaimer", &ClaimConfig::default()).await
        })
    };
    let commit = {
        let pool = db.app.clone();
        let clock = clock.clone();
        let barrier = barrier.clone();
        let reference = c.clone();
        tokio::spawn(async move {
            barrier.wait().await;
            commit_result(
                &pool,
                clock.as_ref(),
                &Actor::System,
                receipt(reference, StepResult::Succeeded),
            )
            .await
        })
    };
    barrier.wait().await;
    tokio::time::timeout(StdDuration::from_secs(5), async {
        loop {
            let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock' AND pid <> pg_backend_pid()").fetch_one(&db.admin).await.unwrap();
            if waiting > 0 { break; }
            tokio::task::yield_now().await;
        }
    }).await.expect("a transaction must wait on the held run");
    blocker.commit().await.unwrap();
    let (reclaimed, committed) = tokio::time::timeout(StdDuration::from_secs(5), async {
        (reclaim.await.unwrap(), commit.await.unwrap())
    })
    .await
    .expect("reclaim and commit must finish without deadlock");
    let reclaimed = reclaimed.expect("reclaim must not deadlock");
    match committed.expect("commit must not deadlock") {
        CommitOutcome::Stale => {
            assert_eq!(reclaimed, vec![c.step_id]);
            assert_eq!(status(&db, "context").await, "ready");
        }
        CommitOutcome::Committed { .. } => {
            assert!(reclaimed.is_empty());
            assert_eq!(status(&db, "context").await, "succeeded");
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
}

#[tokio::test]
async fn commit_lock_contention_exhausts_without_writes_then_retries() {
    let (db, clock) = workflow_fixture().await;
    let claim = claim(&db, &clock).await;
    let before = counts(&db).await;
    let mut blocker = db.admin.begin().await.unwrap();
    sqlx::query("SELECT id FROM olympus.step WHERE id=$1 FOR UPDATE")
        .bind(claim.step_id.0)
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(claim.clone(), StepResult::Succeeded),
        ),
    )
    .await
    .expect("contended commit must finish within retry bound");
    assert!(matches!(result, Err(CommitError::LockContended)));
    assert_eq!(counts(&db).await, before);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(receipts, 0);
    assert_eq!(status(&db, "analysis").await, "pending");
    blocker.commit().await.unwrap();
    assert!(matches!(
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(claim, StepResult::Succeeded)
        )
        .await
        .unwrap(),
        CommitOutcome::Committed { .. }
    ));
    assert_eq!(status(&db, "analysis").await, "ready");
}

#[tokio::test]
async fn dispatcher_commits_late_result_after_lease_expiry_without_reexecution() {
    use olympus_orchestrator::{
        dispatch::{DispatchOutcome, Dispatcher, StepExecutor, StepReceiptBody},
        queue::QueueWorker,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct PausedExecutor {
        started: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        calls: Arc<AtomicUsize>,
    }
    #[async_trait::async_trait]
    impl StepExecutor for PausedExecutor {
        async fn execute(&self, _: &olympus_postgres::storage::claims::Claim) -> StepReceiptBody {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.started.notify_one();
            self.release.notified().await;
            StepReceiptBody {
                result: StepResult::Succeeded,
                artifacts: vec![],
                detail: serde_json::json!({}),
            }
        }
    }
    let (db, clock) = workflow_fixture().await;
    let clock = Arc::new(clock);
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let cfg = ClaimConfig {
        lease_ms: 5000,
        heartbeat_ms: 1000,
        ..ClaimConfig::default()
    };
    let exec = Arc::new(olympus_postgres::PgExecution::new(
        db.app.clone(),
        clock.clone(),
    ));
    let dispatcher = Dispatcher {
        queue: QueueWorker {
            queue: exec.clone(),
            worker_id: "late".into(),
            cfg: cfg.clone(),
        },
        engine: exec,
        executor: Arc::new(PausedExecutor {
            started: started.clone(),
            release: release.clone(),
            calls: calls.clone(),
        }),
    };
    let task = tokio::spawn(async move { dispatcher.run_once().await });
    started.notified().await;
    let (id, token): (uuid::Uuid, i64) =
        sqlx::query_as("SELECT id, fencing_token FROM olympus.step WHERE node_key='context'")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    clock.advance(Duration::milliseconds(5001));
    let claim = ClaimRef {
        step_id: olympus_domain::ids::StepId(id),
        fencing_token: token,
    };
    assert!(matches!(
        olympus_postgres::storage::claims::heartbeat(&db.app, clock.as_ref(), &claim, &cfg).await,
        Err(olympus_postgres::storage::claims::ClaimError::LeaseExpired)
    ));
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let mut blocker = db.admin.begin().await.unwrap();
    sqlx::query("SELECT id FROM olympus.step WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    release.notify_one();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    blocker.commit().await.unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(
        result,
        DispatchOutcome::Completed(CommitOutcome::Committed { .. })
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn commit_run_lock_contention_is_bounded_and_retryable() {
    let (db, clock) = workflow_fixture().await;
    let claim = claim(&db, &clock).await;
    let before = counts(&db).await;
    let mut blocker = db.admin.begin().await.unwrap();
    sqlx::query("SELECT id FROM olympus.run WHERE id=(SELECT run_id FROM olympus.step WHERE id=$1) FOR UPDATE")
        .bind(claim.step_id.0).fetch_one(&mut *blocker).await.unwrap();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(claim.clone(), StepResult::Succeeded),
        ),
    )
    .await
    .expect("run lock contention must finish within retry bound");
    assert!(matches!(result, Err(CommitError::LockContended)));
    assert_eq!(counts(&db).await, before);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.step_receipt")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(receipts, 0);
    assert_eq!(status(&db, "context").await, "claimed");
    assert_eq!(status(&db, "analysis").await, "pending");
    blocker.commit().await.unwrap();
    assert!(matches!(
        commit_result(
            &db.app,
            &clock,
            &Actor::System,
            receipt(claim, StepResult::Succeeded)
        )
        .await
        .unwrap(),
        CommitOutcome::Committed { .. }
    ));
    assert_eq!(status(&db, "analysis").await, "ready");
}

async fn seed_artifact(db: &TestDb, step_id: uuid::Uuid, artifact_id: uuid::Uuid, name: &str) {
    sqlx::query("INSERT INTO olympus.artifact (id,project_id,run_id,step_id,name,media_type,size_bytes,sha256,storage_key,created_by,created_at) SELECT $1,project_id,run_id,id,$3,'text/plain',0,decode(repeat('00',32),'hex'),'projects/'||project_id::text||'/artifacts/'||$1::text,'fixture',now() FROM olympus.step WHERE id=$2")
        .bind(artifact_id)
        .bind(step_id)
        .bind(name)
        .execute(&db.admin)
        .await
        .expect("artifact fixture row inserts");
}
