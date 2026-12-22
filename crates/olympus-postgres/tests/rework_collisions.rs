//! Two gates that fail on one run (rust-core AC-05, ARCH-19).

mod stranded;

use olympus_domain::workflow::{failure::FailureClass, step_result::StepResult};
use serde_json::json;
use stranded::{Node, World};

fn agent(key: &'static str) -> Node {
    (key, "agent", json!({}))
}

fn gate(key: &'static str) -> Node {
    (key, "gate", json!({}))
}

fn rejected_by_gate() -> StepResult {
    StepResult::GateFailed {
        reason: "tests".into(),
    }
}

/// `implement` behind the gates `lint` and `tests`, which both send it back, beside `quota`.
async fn two_gates(max_iterations: u32) -> World {
    let nodes = [
        agent("quota"),
        agent("implement"),
        gate("lint"),
        gate("tests"),
    ];
    World::start_with_rework(
        &nodes,
        &[("implement", "lint"), ("implement", "tests")],
        &[
            ("lint", "implement", max_iterations),
            ("tests", "implement", max_iterations),
        ],
    )
    .await
}

/// The iterations of `node` that a worker holds or can claim.
async fn open_iterations(world: &World, node: &str) -> Vec<i32> {
    sqlx::query_scalar("SELECT iteration FROM olympus.step WHERE run_id=$1 AND node_key=$2 AND status IN ('ready','claimed') ORDER BY iteration")
        .bind(world.run.0)
        .bind(node)
        .fetch_all(&world.db.admin)
        .await
        .expect("read the open steps")
}

/// Both gates fail while the run is parked, then the owner resumes it.
async fn both_gates_fail_while_parked(max_iterations: u32) -> World {
    let world = two_gates(max_iterations).await;
    let claims = world.claim_all().await;
    world
        .commit(&claims["implement"], StepResult::Succeeded)
        .await;
    let gates = world.claim_all().await;
    world
        .commit(
            &claims["quota"],
            StepResult::Failed {
                class: FailureClass::QuotaExhausted,
                message: "quota".into(),
            },
        )
        .await;
    world.commit(&gates["lint"], rejected_by_gate()).await;
    world.commit(&gates["tests"], rejected_by_gate()).await;
    world.resume().await;
    world
}

#[tokio::test]
async fn gate_at_the_shared_rework_limit_on_resume_is_blocked() {
    let world = both_gates_fail_while_parked(1).await;
    assert_eq!(
        world.run_state().await,
        ("blocked".into(), Some("rework_limit_reached".into()))
    );
    // `lint` is settled first and takes the only iteration, so `tests` is at the limit.
    assert_eq!(world.step_state("tests").await, "blocked");
}

#[tokio::test]
async fn two_gate_failures_leave_one_open_rework_step() {
    let world = two_gates(3).await;
    let mut claims = world.claim_all().await;
    let quota = claims.remove("quota").expect("claim the bystander");
    world.commit(&quota, StepResult::Succeeded).await;
    world
        .commit(&claims["implement"], StepResult::Succeeded)
        .await;
    let gates = world.claim_all().await;
    world.commit(&gates["lint"], rejected_by_gate()).await;
    world.commit(&gates["tests"], rejected_by_gate()).await;

    let open = open_iterations(&world, "implement").await;
    assert_eq!(open.len(), 1, "open iterations of implement: {open:?}");

    world.work().await;
    assert_eq!(world.run_state().await, ("succeeded".into(), None));
}

#[tokio::test]
async fn two_gate_failures_on_a_parked_run_leave_one_open_rework_step() {
    let world = both_gates_fail_while_parked(3).await;

    let open = open_iterations(&world, "implement").await;
    assert_eq!(open.len(), 1, "open iterations of implement: {open:?}");
}
