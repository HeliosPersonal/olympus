// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
use olympus_domain::workflow::graph::WorkflowGraph;
use serde_json::json;

#[test]
fn default_graph_shape() {
    let graph = WorkflowGraph::default_graph();
    let value = serde_json::to_value(&graph).unwrap();
    let nodes = value["nodes"].as_array().unwrap();
    let expected = [
        ("context", "agent", Some("explorer")),
        ("analysis", "agent", Some("analyst")),
        ("developer", "agent", Some("developer")),
        ("qa", "agent", Some("qa")),
        ("join_dev_qa", "join", None),
        ("oracle_review", "agent", Some("oracle")),
        ("oracle_gate", "gate", None),
        ("ci", "operation", None),
        ("approval", "human", None),
        ("deploy", "operation", None),
    ];
    assert_eq!(value["schema_version"], 1);
    assert_eq!(nodes.len(), expected.len());
    for (node, (key, kind, role)) in nodes.iter().zip(expected) {
        assert_eq!(node["key"], key);
        assert_eq!(node["kind"], kind);
        assert_eq!(node["role"], json!(role));
        let config = match key {
            "ci" => json!({"operation":"ci"}),
            "approval" => json!({"approval_scope":"production"}),
            "deploy" => json!({"operation":"deploy"}),
            _ => json!({}),
        };
        assert_eq!(node["config"], config);
    }
    let edges = value["edges"].as_array().unwrap();
    let expected_edges = [
        ("context", "analysis"),
        ("analysis", "developer"),
        ("analysis", "qa"),
        ("developer", "join_dev_qa"),
        ("qa", "join_dev_qa"),
        ("join_dev_qa", "oracle_review"),
        ("oracle_review", "oracle_gate"),
        ("oracle_gate", "ci"),
        ("ci", "approval"),
        ("approval", "deploy"),
    ];
    assert_eq!(edges.len(), 11);
    for (edge, (from, to)) in edges.iter().zip(expected_edges) {
        assert_eq!(edge["from"], from);
        assert_eq!(edge["to"], to);
        assert_eq!(edge["kind"], "next");
        assert!(edge["max_iterations"].is_null());
    }
    assert_eq!(
        edges[10],
        json!({"from":"oracle_gate","to":"developer","kind":"rework","max_iterations":3})
    );
    assert_eq!(
        graph
            .initial_ready_nodes()
            .iter()
            .map(|n| n.key.as_str())
            .collect::<Vec<_>>(),
        vec!["context"]
    );
}

use olympus_domain::{domain::actor::Actor, ids::ProjectId, ids::TaskId};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    workflow::revisions::publish_revision, workflow::seed::create_project_with_default_workflow,
    workflow::start_run::Failpoint, workflow::start_run::RequestKey,
    workflow::start_run::StartRunCommand, workflow::start_run::StartRunError,
    workflow::start_run::start_run, workflow::start_run::start_run_with_failpoint,
};
use olympus_testkit::{TestDb, fixtures::insert_task, new_id};
use sqlx::Row;

async fn setup() -> (TestDb, ProjectId, TaskId) {
    let db = TestDb::fresh().await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "test-project",
        "Test",
        &Actor::System,
    )
    .await
    .expect("seed test project");
    let task = TaskId(new_id());
    sqlx::query("INSERT INTO olympus.task (id, project_id, task_key, title, created_at, updated_at) VALUES ($1,$2,'T-1','Task',now(),now())")
        .bind(task.0).bind(project.0).execute(&db.admin).await.expect("insert test task");
    (db, project, task)
}

fn command(project_id: ProjectId, task_id: TaskId, key: &str) -> StartRunCommand {
    StartRunCommand {
        project_id, task_id, request_key: RequestKey::try_from(key.to_owned()).expect("validate fixture request key"),
        expected_task_revision: 1, workflow_key: "default".into(), expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}})).expect("parse fixture role policy"),
        budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null})).expect("parse fixture budget"),
        route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]})).expect("parse fixture route"),
        actor: Actor::System,
    }
}

async fn counts(db: &TestDb) -> [i64; 4] {
    let row = sqlx::query("SELECT (SELECT count(*) FROM olympus.run) AS runs, (SELECT count(*) FROM olympus.step) AS steps, (SELECT count(*) FROM olympus.execution_history) AS history, (SELECT count(*) FROM olympus.request_key) AS keys")
        .fetch_one(&db.admin).await.expect("count persisted rows");
    [
        row.get("runs"),
        row.get("steps"),
        row.get("history"),
        row.get("keys"),
    ]
}

#[tokio::test]
async fn run_pins_all_inputs() {
    let (db, project, task) = setup().await;
    let cmd = command(project, task, "pins");
    let expected_policy = serde_json::to_value(&cmd.role_policy).unwrap();
    let expected_budget = serde_json::to_value(&cmd.budget).unwrap();
    let expected_route = serde_json::to_value(&cmd.route).unwrap();
    let output = start_run(&db.app, &SystemClock, cmd).await.unwrap();
    let row = sqlx::query("SELECT * FROM olympus.run WHERE id=$1")
        .bind(output.run.id.0)
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(row.get::<uuid::Uuid, _>("project_id"), project.0);
    assert_eq!(row.get::<uuid::Uuid, _>("task_id"), task.0);
    assert_eq!(row.get::<i32, _>("task_revision"), 1);
    assert_eq!(
        row.get::<uuid::Uuid, _>("workflow_revision_id"),
        output.run.workflow_revision_id.0
    );
    assert_eq!(row.get::<String, _>("source_revision"), "a".repeat(40));
    assert_eq!(row.get::<i32, _>("semantics_version"), 1);
    assert_eq!(
        row.get::<serde_json::Value, _>("role_policy"),
        expected_policy
    );
    assert_eq!(row.get::<serde_json::Value, _>("budget"), expected_budget);
    assert_eq!(row.get::<serde_json::Value, _>("route"), expected_route);
}

#[tokio::test]
async fn run_steps_and_history_commit_together() {
    let (db, project, task) = setup().await;
    let output = start_run(&db.app, &SystemClock, command(project, task, "commit"))
        .await
        .unwrap();
    assert_eq!(counts(&db).await, [1, 10, 2, 1]);
    assert_eq!(output.steps.len(), 10);
    let rows =
        sqlx::query("SELECT node_key, status::text AS status FROM olympus.step ORDER BY node_key")
            .fetch_all(&db.admin)
            .await
            .unwrap();
    assert_eq!(
        rows.iter()
            .filter(|r| r.get::<String, _>("status") == "ready")
            .map(|r| r.get::<String, _>("node_key"))
            .collect::<Vec<_>>(),
        vec!["context"]
    );
    assert_eq!(
        rows.iter()
            .filter(|r| r.get::<String, _>("status") == "pending")
            .count(),
        9
    );
    let events: Vec<String> =
        sqlx::query_scalar("SELECT event_name FROM olympus.execution_history ORDER BY seq")
            .fetch_all(&db.admin)
            .await
            .unwrap();
    assert_eq!(events, vec!["workflow.run.created", "workflow.step.ready"]);
}

#[tokio::test]
async fn identical_replay_returns_original_run() {
    let (db, project, task) = setup().await;
    let first = start_run(&db.app, &SystemClock, command(project, task, "replay"))
        .await
        .unwrap();
    let second = start_run(&db.app, &SystemClock, command(project, task, "replay"))
        .await
        .unwrap();
    assert!(!first.replayed);
    assert!(second.replayed);
    assert_eq!(first.run.id, second.run.id);
    assert_eq!(counts(&db).await, [1, 10, 2, 1]);
}

#[tokio::test]
async fn concurrent_replay_creates_one_run() {
    let (db, project, task) = setup().await;
    let mut jobs = Vec::new();
    for _ in 0..8 {
        let pool = db.app.clone();
        jobs.push(tokio::spawn(async move {
            start_run(&pool, &SystemClock, command(project, task, "concurrent"))
                .await
                .unwrap()
        }));
    }
    let mut ids = Vec::new();
    for job in jobs {
        ids.push(job.await.unwrap().run.id);
    }
    assert!(ids.iter().all(|id| *id == ids[0]));
    assert_eq!(counts(&db).await, [1, 10, 2, 1]);
}

#[tokio::test]
async fn same_key_different_body_conflicts() {
    let (db, project, task) = setup().await;
    start_run(&db.app, &SystemClock, command(project, task, "conflict"))
        .await
        .unwrap();
    let mut changed = command(project, task, "conflict");
    changed.source_revision = "b".repeat(40);
    assert!(matches!(
        start_run(&db.app, &SystemClock, changed).await,
        Err(StartRunError::KeyConflict)
    ));
    assert_eq!(counts(&db).await, [1, 10, 2, 1]);
}

#[tokio::test]
async fn stale_task_revision_is_rejected() {
    let (db, project, task) = setup().await;
    let mut cmd = command(project, task, "stale-task");
    cmd.expected_task_revision = 2;
    assert!(matches!(
        start_run(&db.app, &SystemClock, cmd).await,
        Err(StartRunError::StaleTaskRevision { current: 1 })
    ));
    assert_eq!(counts(&db).await, [0, 0, 0, 0]);
}

#[tokio::test]
async fn stale_workflow_revision_is_rejected() {
    let (db, project, task) = setup().await;
    let mut cmd = command(project, task, "stale-workflow");
    cmd.expected_workflow_revision = Some(2);
    assert!(matches!(
        start_run(&db.app, &SystemClock, cmd).await,
        Err(StartRunError::StaleWorkflowRevision { current: 1 })
    ));
    assert_eq!(counts(&db).await, [0, 0, 0, 0]);
}

#[tokio::test]
async fn failpoint_leaves_no_rows() {
    let (db, project, task) = setup().await;
    for (key, point) in [
        ("after-run", Failpoint::AfterRunInsert),
        ("after-step", Failpoint::AfterStepInsert),
        ("before-commit", Failpoint::BeforeCommit),
    ] {
        assert!(matches!(
            start_run_with_failpoint(&db.app, &SystemClock, command(project, task, key), point)
                .await,
            Err(StartRunError::Injected)
        ));
        assert_eq!(counts(&db).await, [0, 0, 0, 0]);
    }
    let second = insert_task(&db, project, "T-2", "Task").await.id;
    let third = insert_task(&db, project, "T-3", "Task").await.id;
    for (key, task) in [
        ("after-run", task),
        ("after-step", second),
        ("before-commit", third),
    ] {
        start_run(&db.app, &SystemClock, command(project, task, key))
            .await
            .unwrap();
    }
    assert_eq!(counts(&db).await, [3, 30, 6, 3]);
}

#[tokio::test]
async fn default_workflow_is_seeded() {
    let (db, project, _) = setup().await;
    let row = sqlx::query("SELECT revision, graph, graph_sha256 FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key='default'").bind(project.0).fetch_one(&db.admin).await.unwrap();
    let graph = WorkflowGraph::default_graph();
    assert_eq!(row.get::<i32, _>("revision"), 1);
    assert_eq!(
        row.get::<serde_json::Value, _>("graph"),
        serde_json::to_value(&graph).unwrap()
    );
    assert_eq!(
        row.get::<Vec<u8>, _>("graph_sha256"),
        graph.sha256().to_vec()
    );
}

#[tokio::test]
async fn run_starts_from_default_revision() {
    let (db, project, task) = setup().await;
    let run = start_run(&db.app, &SystemClock, command(project, task, "default"))
        .await
        .unwrap();
    assert_eq!(run.run.workflow_key, "default");
    assert_eq!(run.run.workflow_revision, 1);
}

#[tokio::test]
async fn new_revision_affects_only_future_runs() {
    let (db, project, task) = setup().await;
    let first = start_run(&db.app, &SystemClock, command(project, task, "first"))
        .await
        .unwrap();
    let mut graph = WorkflowGraph::default_graph();
    graph.nodes[0].title = "Changed title".into();
    let revision = publish_revision(
        &db.app,
        &SystemClock,
        project,
        "default",
        &graph,
        &Actor::System,
    )
    .await
    .unwrap();
    assert_eq!(revision.revision, 2);
    let other = insert_task(&db, project, "T-2", "Task").await.id;
    let second = start_run(&db.app, &SystemClock, command(project, other, "second"))
        .await
        .unwrap();
    assert_eq!(first.run.workflow_revision, 1);
    assert_eq!(second.run.workflow_revision, 2);
    let pinned: uuid::Uuid =
        sqlx::query_scalar("SELECT workflow_revision_id FROM olympus.run WHERE id=$1")
            .bind(first.run.id.0)
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(pinned, first.run.workflow_revision_id.0);
    assert_ne!(pinned, second.run.workflow_revision_id.0);
    let idle = insert_task(&db, project, "T-3", "Task").await.id;
    let mut stale = command(project, idle, "stale");
    stale.expected_workflow_revision = Some(1);
    assert!(matches!(
        start_run(&db.app, &SystemClock, stale).await,
        Err(StartRunError::StaleWorkflowRevision { current: 2 })
    ));
    assert_eq!(counts(&db).await, [2, 20, 4, 2]);
}

#[tokio::test]
async fn validation_rejects_bad_inputs() {
    let (db, project, task) = setup().await;
    for case in 0..4 {
        let mut cmd = command(project, task, &format!("invalid-{case}"));
        match case {
            0 => cmd.source_revision = "a".repeat(39),
            1 => cmd.source_revision = "A".repeat(40),
            2 => cmd.budget.max_wall_clock_ms = 59999,
            _ => cmd.budget.max_attempts_per_step = 11,
        }
        assert!(
            matches!(
                start_run(&db.app, &SystemClock, cmd).await,
                Err(StartRunError::Validation(_))
            ),
            "case {case}"
        );
    }
    assert_eq!(counts(&db).await, [0, 0, 0, 0]);
}
