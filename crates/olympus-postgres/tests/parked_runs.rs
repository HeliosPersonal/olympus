//! Steps that settle while a run is parked on a quota or an expired login.

mod stranded;

use chrono::Duration;
use olympus_app::execution::{Claim, Housekeeping, StepEngine};
use olympus_domain::workflow::{failure::FailureClass, step_result::StepResult};
use olympus_postgres::workflow::cancel::cancel_run;
use serde_json::json;
use stranded::{Node, World, owner};

fn succeeded() -> (String, Option<String>) {
    ("succeeded".into(), None)
}

fn blocked(reason: &str) -> (String, Option<String>) {
    ("blocked".into(), Some(reason.into()))
}

fn agent(key: &'static str) -> Node {
    (key, "agent", json!({}))
}

fn ship() -> Node {
    ("ship", "operation", json!({"operation":"ci"}))
}

async fn park(world: &World, claim: &Claim) {
    let failure = StepResult::Failed {
        class: FailureClass::QuotaExhausted,
        message: "quota".into(),
    };
    world.commit(claim, failure).await;
    assert_eq!(world.run_state().await, blocked("quota_exhausted"));
}

/// `build` and `ship` behind it, beside `quota`, which parks the run before `build` commits.
async fn sibling_committed_while_parked() -> World {
    let nodes = [agent("quota"), agent("build"), ship()];
    let world = World::start(&nodes, &[("build", "ship")]).await;
    let claims = world.claim_all().await;
    park(&world, &claims["quota"]).await;
    world.commit(&claims["build"], StepResult::Succeeded).await;
    assert_eq!(world.step_state("ship").await, "pending");
    world
}

#[tokio::test]
async fn sibling_commit_on_a_parked_run_drains_after_resume() {
    let world = sibling_committed_while_parked().await;
    world.resume().await;
    world.work().await;
    assert_eq!(world.step_state("ship").await, "succeeded");
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn retry_timer_resume_drains_a_sibling_commit() {
    let world = sibling_committed_while_parked().await;
    world.clock.advance(Duration::seconds(901));
    assert_eq!(world.engine.fire_due_timers(10).await.expect("fire"), 1);
    world.work().await;
    assert_eq!(world.step_state("ship").await, "succeeded");
    assert_eq!(world.run_state().await, succeeded());
}

async fn decided_while_parked(decision: &str) -> World {
    let nodes = [agent("quota"), ("approval", "human", json!({})), ship()];
    let world = World::start(&nodes, &[("approval", "ship")]).await;
    let claims = world.claim_all().await;
    world
        .engine
        .begin_wait(&claims["approval"])
        .await
        .expect("begin wait");
    park(&world, &claims["quota"]).await;
    world.decide(decision).await;
    world
}

#[tokio::test]
async fn approval_on_a_parked_run_drains_after_resume() {
    let world = decided_while_parked("approved").await;
    world.resume().await;
    world.work().await;
    assert_eq!(world.step_state("ship").await, "succeeded");
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn rejection_on_a_parked_run_blocks_it_after_resume() {
    let world = decided_while_parked("rejected").await;
    world.resume().await;
    assert_eq!(world.run_state().await, blocked("step_rejected"));
}

/// `implement` and the gate `check` that sends it back, beside `quota`.
async fn gated(max_iterations: u32) -> World {
    let nodes = [
        agent("quota"),
        agent("implement"),
        ("check", "gate", json!({})),
    ];
    World::start_with_rework(
        &nodes,
        &[("implement", "check")],
        &[("check", "implement", max_iterations)],
    )
    .await
}

fn rejected_by_gate() -> StepResult {
    StepResult::GateFailed {
        reason: "tests".into(),
    }
}

#[tokio::test]
async fn gate_failure_on_a_parked_run_starts_rework_after_resume() {
    let world = gated(2).await;
    let claims = world.claim_all().await;
    world
        .commit(&claims["implement"], StepResult::Succeeded)
        .await;
    let check = world.claim().await.expect("claim the gate");
    park(&world, &claims["quota"]).await;
    world.commit(&check, rejected_by_gate()).await;

    world.resume().await;
    assert_eq!(world.run_state().await, ("running".into(), None));
    assert_eq!(world.step_state("implement").await, "ready");
    assert_eq!(world.step_state("check").await, "pending");

    world.work().await;
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn gate_at_its_rework_limit_on_a_parked_run_blocks_it_after_resume() {
    let world = gated(1).await;
    let claims = world.claim_all().await;
    world
        .commit(&claims["implement"], StepResult::Succeeded)
        .await;
    let check = world.claim().await.expect("claim the gate");
    world.commit(&check, rejected_by_gate()).await;
    let implement = world.claim().await.expect("claim the rework");
    world.commit(&implement, StepResult::Succeeded).await;
    let check = world.claim().await.expect("claim the gate again");
    park(&world, &claims["quota"]).await;
    world.commit(&check, rejected_by_gate()).await;

    world.resume().await;
    assert_eq!(world.run_state().await, blocked("rework_limit_reached"));
}

#[tokio::test]
async fn second_gate_failure_on_a_parked_run_counts_the_first_rework() {
    let nodes = [
        agent("quota"),
        agent("implement"),
        ("lint", "gate", json!({})),
        ("tests", "gate", json!({})),
    ];
    let world = World::start_with_rework(
        &nodes,
        &[("implement", "lint"), ("implement", "tests")],
        &[("lint", "implement", 1), ("tests", "implement", 1)],
    )
    .await;
    let claims = world.claim_all().await;
    world
        .commit(&claims["implement"], StepResult::Succeeded)
        .await;
    let gates = world.claim_all().await;
    park(&world, &claims["quota"]).await;
    world.commit(&gates["lint"], rejected_by_gate()).await;
    world.commit(&gates["tests"], rejected_by_gate()).await;

    world.resume().await;
    assert_eq!(world.run_state().await, blocked("rework_limit_reached"));
}

fn failed_with(class: FailureClass) -> StepResult {
    StepResult::Failed {
        class,
        message: "failed".into(),
    }
}

/// `first` and `second` side by side; `first` has failed with `class` and parked the run.
async fn parked_beside_a_claimed_agent(class: FailureClass) -> (World, Claim) {
    let nodes = [agent("first"), agent("second")];
    let world = World::start(&nodes, &[]).await;
    let mut claims = world.claim_all().await;
    world.commit(&claims["first"], failed_with(class)).await;
    let second = claims.remove("second").expect("claim the second agent");
    (world, second)
}

#[tokio::test]
async fn quota_failure_on_a_parked_run_parks_the_step() {
    let (world, second) = parked_beside_a_claimed_agent(FailureClass::QuotaExhausted).await;
    world
        .commit(&second, failed_with(FailureClass::QuotaExhausted))
        .await;
    assert_eq!(world.step_state("second").await, "blocked");
    assert_eq!(world.run_state().await, blocked("quota_exhausted"));

    world.resume().await;
    world.work().await;
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn retry_timers_drain_two_steps_parked_on_a_quota() {
    let (world, second) = parked_beside_a_claimed_agent(FailureClass::QuotaExhausted).await;
    world.clock.advance(Duration::seconds(1));
    world
        .commit(&second, failed_with(FailureClass::QuotaExhausted))
        .await;

    world.clock.advance(Duration::seconds(899));
    assert_eq!(world.engine.fire_due_timers(10).await.expect("fire"), 1);
    world.work().await;
    assert_eq!(world.step_state("second").await, "blocked");

    world.clock.advance(Duration::seconds(1));
    assert_eq!(world.engine.fire_due_timers(10).await.expect("fire"), 1);
    world.work().await;
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn transient_failure_on_a_parked_run_is_retried() {
    let (world, second) = parked_beside_a_claimed_agent(FailureClass::QuotaExhausted).await;
    world
        .commit(&second, failed_with(FailureClass::Transient))
        .await;
    assert_eq!(world.step_state("second").await, "ready");
    assert_eq!(world.run_state().await, blocked("quota_exhausted"));

    world.resume().await;
    world.clock.advance(Duration::seconds(5));
    world.work().await;
    assert_eq!(world.run_state().await, succeeded());
}

/// An expired login needs the owner, so a quota retry timer must leave the run parked.
async fn drains_only_after_the_owner_resumes(world: World) {
    assert_eq!(world.run_state().await, blocked("auth_expired"));
    world.clock.advance(Duration::seconds(901));
    world.engine.fire_due_timers(10).await.expect("fire");
    assert_eq!(world.run_state().await, blocked("auth_expired"));

    world.resume().await;
    world.work().await;
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn expired_login_on_a_quota_parked_run_waits_for_the_owner() {
    let (world, second) = parked_beside_a_claimed_agent(FailureClass::QuotaExhausted).await;
    world
        .commit(&second, failed_with(FailureClass::AuthExpired))
        .await;
    drains_only_after_the_owner_resumes(world).await;
}

#[tokio::test]
async fn quota_failure_on_an_expired_login_keeps_waiting_for_the_owner() {
    let (world, second) = parked_beside_a_claimed_agent(FailureClass::AuthExpired).await;
    world
        .commit(&second, failed_with(FailureClass::QuotaExhausted))
        .await;
    drains_only_after_the_owner_resumes(world).await;
}

#[tokio::test]
async fn failure_on_a_cancelling_run_is_not_retried() {
    let (world, second) = parked_beside_a_claimed_agent(FailureClass::QuotaExhausted).await;
    cancel_run(
        &world.db.app,
        world.clock.as_ref(),
        world.run,
        &owner(),
        "stop",
    )
    .await
    .expect("cancel");
    world
        .commit(&second, failed_with(FailureClass::QuotaExhausted))
        .await;
    assert_eq!(world.step_state("second").await, "failed");
    assert_eq!(world.run_state().await.0, "cancelled");
}
