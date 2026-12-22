//! A rerun must leave a run that can finish: abandoned, parked and superseded work.

use chrono::Duration;
use olympus_app::{
    execution::{Housekeeping, WorkQueue},
    tasks::{TaskBoard, TaskError},
};
use olympus_domain::{
    storage::claims::ClaimConfig,
    workflow::{failure::FailureClass, step_result::StepResult},
};
use olympus_postgres::workflow::start_run::{RequestKey, StartRunCommand, start_run};
use serde_json::json;

use crate::{
    rerun::{agent, board, finish, ids, latest, permanent, running},
    stranded::{Node, World, owner},
};

/// Lets every lease run out and reclaims the abandoned claims.
async fn reclaim(world: &World) {
    world.clock.advance(Duration::hours(1));
    world
        .engine
        .reclaim_expired("reaper", &ClaimConfig::default())
        .await
        .expect("reclaim the expired leases");
}

async fn rerun(world: &World, node: &str) -> Result<i32, TaskError> {
    let (project, _) = ids(world).await;
    board(world)
        .rerun(project, world.run, node, &owner())
        .await
        .map(|outcome| outcome.iteration)
}

/// Puts a claimed step at its last attempt.
async fn last_attempt(world: &World, node: &str) {
    sqlx::query(
        "UPDATE olympus.step SET attempt_count=max_attempts WHERE run_id=$1 AND node_key=$2",
    )
    .bind(world.run.0)
    .bind(node)
    .execute(&world.db.admin)
    .await
    .expect("use up the attempts");
}

/// Every node has one step that was not superseded, and that step succeeded.
async fn assert_finished(world: &World) {
    let steps: Vec<(String, Vec<String>)> = sqlx::query_as("SELECT node_key, COALESCE(array_agg(status::text) FILTER (WHERE status NOT IN ('failed','cancelled','rejected')), '{}') FROM olympus.step WHERE run_id=$1 GROUP BY node_key ORDER BY node_key")
        .bind(world.run.0)
        .fetch_all(&world.db.admin)
        .await
        .expect("read the steps");
    for (node, live) in steps {
        assert_eq!(live, ["succeeded"], "{node}");
    }
    assert_eq!(world.run_state().await.0, "succeeded");
}

#[tokio::test]
async fn rerun_recovers_an_abandoned_sibling_in_the_default_graph() {
    let nodes: [Node; 10] = [
        agent("context"),
        agent("analysis"),
        agent("developer"),
        agent("qa"),
        ("join_dev_qa", "join", json!({})),
        agent("oracle_review"),
        ("oracle_gate", "gate", json!({})),
        ("ci", "operation", json!({"operation":"ci"})),
        ("approval", "human", json!({"approval_scope":"production"})),
        ("deploy", "operation", json!({"operation":"deploy"})),
    ];
    let world = World::start_with_rework(
        &nodes,
        &[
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
        ],
        &[("oracle_gate", "developer", 3)],
    )
    .await;
    finish(&world, "context", StepResult::Succeeded).await;
    finish(&world, "analysis", StepResult::Succeeded).await;
    let claims = world.claim_all().await;
    world.commit(&claims["developer"], permanent()).await;
    reclaim(&world).await;
    assert_eq!(world.step_state("qa").await, "cancelled");

    assert_eq!(rerun(&world, "developer").await.expect("rerun"), 1);
    world.work().await;
    assert_eq!(world.step_state("approval").await, "waiting");
    assert_eq!(latest(&world, "qa").await.1, 1);
    world.decide("approved").await;
    world.work().await;
    assert_finished(&world).await;
}

#[tokio::test]
async fn rerun_recovers_the_lease_cancelled_after_an_attempt_ceiling() {
    let world = World::start(
        &[agent("left"), agent("right"), agent("merge")],
        &[("left", "merge"), ("right", "merge")],
    )
    .await;
    world.claim_all().await;
    last_attempt(&world, "left").await;
    // The step at its ceiling is reclaimed first.
    sqlx::query("UPDATE olympus.step SET lease_expires_at = lease_expires_at - interval '1 second' WHERE run_id=$1 AND node_key='left'")
        .bind(world.run.0)
        .execute(&world.db.admin)
        .await
        .expect("expire the left lease first");
    reclaim(&world).await;
    assert_eq!(world.run_state().await.0, "failed");
    assert_eq!(world.step_state("left").await, "failed");
    assert_eq!(world.step_state("right").await, "cancelled");

    rerun(&world, "left").await.expect("rerun");
    world.work().await;
    assert_finished(&world).await;
}

#[tokio::test]
async fn rerun_readies_steps_unblocked_while_the_run_was_failed() {
    let world = World::start(
        &[agent("broken"), agent("side"), agent("after")],
        &[("side", "after")],
    )
    .await;
    let claims = world.claim_all().await;
    world.commit(&claims["broken"], permanent()).await;
    world.commit(&claims["side"], StepResult::Succeeded).await;
    assert_eq!(world.step_state("after").await, "pending");

    rerun(&world, "broken").await.expect("rerun");
    assert_eq!(world.step_state("after").await, "ready");
    world.work().await;
    assert_finished(&world).await;
}

#[tokio::test]
async fn parked_step_is_not_rerunnable_and_is_resumed_by_a_sibling_rerun() {
    for (class, reason) in [
        (FailureClass::QuotaExhausted, "quota_exhausted"),
        (FailureClass::AuthExpired, "auth_expired"),
    ] {
        let world = World::start(&[agent("build"), agent("parked")], &[]).await;
        let claims = world.claim_all().await;
        let failure = StepResult::Failed {
            class,
            message: reason.into(),
        };
        world.commit(&claims["parked"], failure).await;
        assert!(matches!(
            rerun(&world, "parked").await,
            Err(TaskError::NotRerunnable)
        ));
        last_attempt(&world, "build").await;
        reclaim(&world).await;
        assert_eq!(world.run_state().await.0, "failed", "{reason}");
        assert_eq!(world.step_state("parked").await, "blocked", "{reason}");

        let refused = rerun(&world, "parked").await;
        assert!(
            matches!(refused, Err(TaskError::NotRerunnable)),
            "{reason}: {refused:?}"
        );

        rerun(&world, "build").await.expect("rerun");
        assert_eq!(world.run_state().await, running());
        let parked: (i32, String, Option<String>) = sqlx::query_as("SELECT iteration, status::text, status_reason FROM olympus.step WHERE run_id=$1 AND node_key='parked'")
            .bind(world.run.0)
            .fetch_one(&world.db.admin)
            .await
            .expect("one parked step");
        assert_eq!(parked, (0, "ready".into(), None), "{reason}");
        world.work().await;
        assert_finished(&world).await;

        world.clock.advance(Duration::hours(1));
        world.engine.fire_due_timers(10).await.expect("fire");
        assert!(world.claim().await.is_none(), "{reason}");
        assert_finished(&world).await;
    }
}

#[tokio::test]
async fn rerun_of_a_run_that_is_not_the_latest_is_refused() {
    let world = World::start(&[agent("build")], &[]).await;
    let (project, task) = ids(&world).await;
    finish(&world, "build", permanent()).await;
    world.clock.advance(Duration::seconds(1));
    let command = StartRunCommand {
        project_id: project,
        request_key: RequestKey::try_from("newer").expect("a request key"),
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
    let newer = start_run(&world.db.app, world.clock.as_ref(), command)
        .await
        .expect("start a newer run")
        .run
        .id;
    board(&world)
        .cancel_run(project, newer, "stop", &owner())
        .await
        .expect("cancel the newer run");

    let result = rerun(&world, "build").await;
    assert!(
        matches!(result, Err(TaskError::NotRerunnable)),
        "{result:?}"
    );
    assert_eq!(world.run_state().await.0, "failed");
    assert_eq!(latest(&world, "build").await.1, 0);
}
