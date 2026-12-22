//! Expired claims of failed, blocked or cancelled runs (rust-core T11 review).

mod stranded;

use chrono::Duration;
use olympus_app::execution::{Housekeeping, WorkQueue};
use olympus_domain::{
    storage::claims::ClaimConfig,
    workflow::{failure::FailureClass, step_result::StepResult},
};
use olympus_postgres::workflow::{cancel::cancel_run, retry::resume_parked_run};
use serde_json::json;
use stranded::{World, owner};

/// `dev` and `qa` both claimed; `dev` then ends with `result` and the worker of `qa` dies.
async fn dead_sibling(result: StepResult) -> World {
    let nodes = [("dev", "agent", json!({})), ("qa", "agent", json!({}))];
    let world = World::start(&nodes, &[]).await;
    let first = world.claim().await.expect("first claim");
    let second = world.claim().await.expect("second claim");
    let (dev, _qa) = if first.node_key == "dev" {
        (first, second)
    } else {
        (second, first)
    };
    world.commit(&dev, result).await;
    assert_eq!(world.slots().await, 1);
    world.reclaim().await;
    assert_eq!(world.slots().await, 1, "a live lease is left alone");
    world.clock.advance(Duration::seconds(31));
    world
}

/// Reads and writes only these tests need.
trait Abandoned {
    async fn reclaim(&self);
    async fn started_attempts(&self) -> i64;
}

impl Abandoned for World {
    async fn reclaim(&self) {
        self.engine
            .reclaim_expired("reclaimer", &ClaimConfig::default())
            .await
            .expect("reclaim");
    }

    async fn started_attempts(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM olympus.attempt WHERE status='started'")
            .fetch_one(&self.db.admin)
            .await
            .expect("count attempts")
    }
}

fn failed(class: FailureClass) -> StepResult {
    StepResult::Failed {
        class,
        message: "boom".into(),
    }
}

#[tokio::test]
async fn expired_claim_of_a_failed_run_frees_its_slot() {
    let world = dead_sibling(failed(FailureClass::Permanent)).await;
    assert_eq!(world.run_state().await.0, "failed");
    world.reclaim().await;
    assert_eq!(world.slots().await, 0);
    assert_eq!(world.started_attempts().await, 0);
    let qa = world.step_state("qa").await;
    assert!(qa != "ready" && qa != "claimed", "terminal run, qa is {qa}");
    assert!(world.claim().await.is_none());
}

#[tokio::test]
async fn expired_claim_of_a_parked_run_is_claimable_after_resume() {
    let world = dead_sibling(failed(FailureClass::QuotaExhausted)).await;
    assert_eq!(world.run_state().await.0, "blocked");
    world.reclaim().await;
    assert_eq!(world.slots().await, 0);
    assert_eq!(world.started_attempts().await, 0);
    resume_parked_run(&world.db.app, world.clock.as_ref(), world.run, &owner())
        .await
        .expect("resume the parked run");
    let mut claimed = Vec::new();
    while let Some(claim) = world.claim().await {
        claimed.push(claim.node_key);
    }
    assert!(claimed.contains(&"qa".to_owned()), "claimed {claimed:?}");
}

#[tokio::test]
async fn expired_claim_of_a_blocked_run_is_not_lost() {
    let world = dead_sibling(StepResult::Rejected {
        reason: "no".into(),
    })
    .await;
    assert_eq!(world.run_state().await.0, "blocked");
    world.reclaim().await;
    assert_eq!(world.slots().await, 0);
    assert_eq!(world.started_attempts().await, 0);
    // No command unblocks a rejected run, so the test puts it back to running.
    sqlx::query("UPDATE olympus.run SET status='running', status_reason=NULL WHERE id=$1")
        .bind(world.run.0)
        .execute(&world.db.admin)
        .await
        .expect("return the run to running");
    let claim = world.claim().await.expect("qa is claimable again");
    assert_eq!(claim.node_key, "qa");
}

#[tokio::test]
async fn expired_claim_of_a_cancelled_run_frees_its_slot() {
    let world = dead_sibling(StepResult::Succeeded).await;
    cancel_run(
        &world.db.app,
        world.clock.as_ref(),
        world.run,
        &owner(),
        "stop",
    )
    .await
    .expect("cancel the run");
    world.clock.advance(Duration::seconds(61));
    world.reclaim().await;
    world.engine.enforce_deadlines().await.expect("deadlines");
    assert_eq!(world.run_state().await.0, "cancelled");
    assert_eq!(world.slots().await, 0);
    assert_eq!(world.step_state("qa").await, "cancelled");
}
