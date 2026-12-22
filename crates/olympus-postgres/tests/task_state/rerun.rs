use olympus_app::tasks::{TaskBoard, TaskError};
use olympus_domain::{
    ids::{ProjectId, RunId, StepId, TaskId},
    workflow::{failure::FailureClass, step_result::StepResult},
};
use olympus_postgres::{
    PgTaskBoard,
    workflow::start_run::{RequestKey, StartRunCommand, start_run},
};
use olympus_testkit::new_id;
use serde_json::{Value, json};

use crate::stranded::{Node, World, owner};

pub(crate) fn agent(key: &'static str) -> Node {
    (key, "agent", json!({}))
}

fn gate() -> Node {
    ("gate", "gate", json!({}))
}

pub(crate) fn permanent() -> StepResult {
    StepResult::Failed {
        class: FailureClass::Permanent,
        message: "broken".into(),
    }
}

fn reject() -> StepResult {
    StepResult::GateFailed {
        reason: "not good".into(),
    }
}

pub(crate) fn board(world: &World) -> PgTaskBoard {
    PgTaskBoard::new(world.db.app.clone(), world.clock.clone())
}

pub(crate) async fn ids(world: &World) -> (ProjectId, TaskId) {
    let (project, task): (uuid::Uuid, uuid::Uuid) =
        sqlx::query_as("SELECT project_id, task_id FROM olympus.run WHERE id=$1")
            .bind(world.run.0)
            .fetch_one(&world.db.admin)
            .await
            .expect("read the run");
    (ProjectId(project), TaskId(task))
}

/// Claims the one ready step of `node` and commits `result`.
pub(crate) async fn finish(world: &World, node: &str, result: StepResult) {
    let claim = world.claim().await.expect("a ready step");
    assert_eq!(claim.node_key, node);
    world.commit(&claim, result).await;
}

pub(crate) async fn latest(world: &World, node: &str) -> (StepId, i32, String, i32) {
    let (id, iteration, status, max): (uuid::Uuid, i32, String, i32) = sqlx::query_as("SELECT id, iteration, status::text, max_attempts FROM olympus.step WHERE run_id=$1 AND node_key=$2 ORDER BY iteration DESC LIMIT 1")
        .bind(world.run.0)
        .bind(node)
        .fetch_one(&world.db.admin)
        .await
        .expect("read the step");
    (StepId(id), iteration, status, max)
}

pub(crate) fn running() -> (String, Option<String>) {
    ("running".into(), None)
}

#[tokio::test]
async fn rerun_from_failed_step() {
    let world = World::start(&[agent("build"), agent("ship")], &[("build", "ship")]).await;
    let (project, task) = ids(&world).await;
    let board = board(&world);
    let actor = owner();
    let rerun = |project: ProjectId, run: RunId, node: &'static str| {
        let (board, actor) = (&board, &actor);
        async move { board.rerun(project, run, node, actor).await }
    };
    finish(&world, "build", permanent()).await;
    assert_eq!(world.run_state().await.0, "failed");
    let previous = latest(&world, "build").await.0;

    assert!(matches!(
        rerun(project, world.run, "nowhere").await,
        Err(TaskError::NotRerunnable)
    ));
    assert!(matches!(
        rerun(project, world.run, "ship").await,
        Err(TaskError::NotRerunnable)
    ));
    assert!(matches!(
        rerun(project, RunId(new_id()), "build").await,
        Err(TaskError::RunNotFound)
    ));
    assert!(matches!(
        rerun(ProjectId(new_id()), world.run, "build").await,
        Err(TaskError::RunNotFound)
    ));

    let outcome = rerun(project, world.run, "build").await.expect("rerun");
    assert_eq!(outcome.run_id, world.run);
    assert_eq!(outcome.iteration, 1);
    assert_eq!(
        latest(&world, "build").await,
        (outcome.step_id, 1, "ready".into(), 3)
    );
    assert_eq!(world.run_state().await, running());
    let finished: bool =
        sqlx::query_scalar("SELECT finished_at IS NOT NULL FROM olympus.run WHERE id=$1")
            .bind(world.run.0)
            .fetch_one(&world.db.admin)
            .await
            .expect("read the run");
    assert!(!finished);
    let history: Vec<(String, String, String, String, Value)> = sqlx::query_as("SELECT from_status, to_status, cause, actor, payload FROM olympus.execution_history WHERE run_id=$1 AND event_name='workflow.run.rerun_started'")
        .bind(world.run.0)
        .fetch_all(&world.db.admin)
        .await
        .expect("read the history");
    assert_eq!(
        history,
        [(
            "failed".into(),
            "running".into(),
            "rerun".into(),
            actor.as_history_string(),
            json!({"schema_version":1,"node_key":"build","iteration":1,"previous_step_id":previous}),
        )]
    );

    world.work().await;
    assert_eq!(world.run_state().await.0, "succeeded");
    assert!(matches!(
        rerun(project, world.run, "build").await,
        Err(TaskError::NotRerunnable)
    ));
    board.cancel(project, task, &actor).await.expect("cancel");
    assert!(matches!(
        rerun(project, world.run, "build").await,
        Err(TaskError::TaskCancelled)
    ));
}

#[tokio::test]
async fn rerun_of_blocked_gate() {
    let world = World::start_with_rework(
        &[agent("build"), gate()],
        &[("build", "gate")],
        &[("gate", "build", 1)],
    )
    .await;
    let (project, task) = ids(&world).await;
    for _ in 0..2 {
        finish(&world, "build", StepResult::Succeeded).await;
        finish(&world, "gate", reject()).await;
    }
    assert_eq!(
        world.run_state().await,
        ("blocked".into(), Some("rework_limit_reached".into()))
    );

    let outcome = board(&world)
        .rerun(project, world.run, "gate", &owner())
        .await
        .expect("rerun the gate");
    assert_eq!(outcome.iteration, 2);
    assert_eq!(latest(&world, "gate").await.2, "ready");
    assert_eq!(world.run_state().await, running());

    // A second live run of the task refuses a rerun of the first.
    finish(&world, "gate", permanent()).await;
    let command = StartRunCommand {
        project_id: project,
        request_key: RequestKey::try_from("second").expect("a request key"),
        task_id: task,
        expected_task_revision: 1,
        workflow_key: "w".into(),
        expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(crate::support::role_policy()).expect("role policy"),
        budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null}))
            .expect("budget"),
        route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]}))
            .expect("route"),
        actor: owner(),
    };
    let second = start_run(&world.db.app, world.clock.as_ref(), command)
        .await
        .expect("start a second run")
        .run
        .id;
    assert!(matches!(
        board(&world).rerun(project, world.run, "gate", &owner()).await,
        Err(TaskError::RunActive { run_id }) if run_id == second
    ));
}

#[tokio::test]
async fn rework_after_gate_rerun_does_not_collide() {
    let world = World::start_with_rework(
        &[agent("developer"), agent("review"), gate()],
        &[("developer", "review"), ("review", "gate")],
        &[("gate", "developer", 3)],
    )
    .await;
    let (project, _) = ids(&world).await;
    finish(&world, "developer", StepResult::Succeeded).await;
    finish(&world, "review", permanent()).await;
    board(&world)
        .rerun(project, world.run, "review", &owner())
        .await
        .expect("rerun the review");
    finish(&world, "review", StepResult::Succeeded).await;
    finish(&world, "gate", reject()).await;
    for node in ["developer", "review", "gate"] {
        assert_eq!(latest(&world, node).await.1, 2, "{node}");
    }
    world.work().await;
    assert_eq!(world.run_state().await.0, "succeeded");
}

#[tokio::test]
async fn rerun_of_both_failed_branches() {
    let world = World::start(
        &[agent("left"), agent("right"), agent("merge")],
        &[("left", "merge"), ("right", "merge")],
    )
    .await;
    let (project, _) = ids(&world).await;
    let claims = world.claim_all().await;
    world.commit(&claims["left"], permanent()).await;
    world.commit(&claims["right"], permanent()).await;
    assert_eq!(world.run_state().await.0, "failed");
    for node in ["left", "right"] {
        let outcome = board(&world)
            .rerun(project, world.run, node, &owner())
            .await
            .expect("rerun a branch");
        assert_eq!(outcome.iteration, 1, "{node}");
    }
    assert_eq!(world.run_state().await, running());
    world.work().await;
    assert_eq!(world.step_state("merge").await, "succeeded");
    assert_eq!(world.run_state().await.0, "succeeded");
}

#[tokio::test]
async fn rerun_cancels_superseded_timers() {
    let world = World::start(&[agent("build")], &[]).await;
    let (project, _) = ids(&world).await;
    finish(&world, "build", permanent()).await;
    let previous = latest(&world, "build").await.0;
    sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,'retry',now(),now())")
        .bind(new_id())
        .bind(project.0)
        .bind(world.run.0)
        .bind(previous.0)
        .execute(&world.db.admin)
        .await
        .expect("insert a pending timer");
    board(&world)
        .rerun(project, world.run, "build", &owner())
        .await
        .expect("rerun");
    let state: String =
        sqlx::query_scalar("SELECT state::text FROM olympus.timer WHERE step_id=$1")
            .bind(previous.0)
            .fetch_one(&world.db.admin)
            .await
            .expect("read the timer");
    assert_eq!(state, "cancelled");
}
