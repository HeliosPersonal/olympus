//! Steps that settle while a run is held for its semantics version (rust-core T11 review).

mod stranded;

use chrono::Duration;
use olympus_app::execution::Housekeeping;
use serde_json::{Value, json};
use stranded::{Node, World};

fn succeeded() -> (String, Option<String>) {
    ("succeeded".into(), None)
}

fn human() -> Node {
    ("approval", "human", json!({}))
}

async fn waiting_for_approval(with_ship: bool) -> World {
    let mut nodes = vec![("prep", "agent", json!({})), human()];
    let mut edges = vec![("prep", "approval")];
    if with_ship {
        nodes.push(("ship", "operation", json!({"operation":"ci"})));
        edges.push(("approval", "ship"));
    }
    let world = World::start(&nodes, &edges).await;
    world.work().await;
    assert_eq!(world.step_state("approval").await, "waiting");
    world
}

async fn hold(world: &World) {
    world.only_build(&[2]).await;
    assert_eq!(
        world.run_state().await,
        (
            "blocked".into(),
            Some("unsupported_semantics_version".into())
        )
    );
}

#[tokio::test]
async fn approval_on_a_held_run_drains_after_resume() {
    let world = waiting_for_approval(true).await;
    hold(&world).await;
    world.decide("approved").await;
    world.only_build(&[1]).await;
    world.work().await;
    assert_eq!(world.step_state("ship").await, "succeeded");
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn approval_as_last_step_of_a_held_run_ends_succeeded() {
    let world = waiting_for_approval(false).await;
    hold(&world).await;
    world.decide("approved").await;
    world.only_build(&[1]).await;
    world.work().await;
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn rejection_while_held_ends_as_without_a_hold() {
    let control = waiting_for_approval(true).await;
    control.decide("rejected").await;
    let expected = control.run_state().await;
    assert_eq!(expected, ("blocked".into(), Some("step_rejected".into())));
    drop(control);

    let world = waiting_for_approval(true).await;
    hold(&world).await;
    world.decide("rejected").await;
    world.only_build(&[1]).await;
    world.work().await;
    assert_eq!(world.run_state().await, expected);
}

async fn waiting_on_timer(config: Value) -> World {
    let nodes = [
        ("prep", "agent", json!({})),
        ("pause", "wait", config),
        ("ship", "operation", json!({"operation":"ci"})),
    ];
    let world = World::start(&nodes, &[("prep", "pause"), ("pause", "ship")]).await;
    world.work().await;
    assert_eq!(world.step_state("pause").await, "waiting");
    hold(&world).await;
    world.clock.advance(Duration::seconds(120));
    assert_eq!(world.engine.fire_due_timers(10).await.expect("fire"), 1);
    world.only_build(&[1]).await;
    world.work().await;
    world
}

#[tokio::test]
async fn wake_timer_on_a_held_run_drains_after_resume() {
    let world = waiting_on_timer(json!({"delay_ms":1000})).await;
    assert_eq!(world.step_state("ship").await, "succeeded");
    assert_eq!(world.run_state().await, succeeded());
}

#[tokio::test]
async fn wait_timeout_on_a_held_run_fails_the_run() {
    let world = waiting_on_timer(json!({"timeout_ms":60000,"correlation_id":"c"})).await;
    assert_eq!(
        world.run_state().await,
        ("failed".into(), Some("step_failed".into()))
    );
}
