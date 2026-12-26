//! The `candidate` step: the one dispatch, its outcome, the pair and what is repeated.

use olympus_domain::workflow::step_result::StepResult;
use olympus_testkit::github::{Endpoint, sign};
use serde_json::{Value, json};

use crate::{
    common::{
        assert_blocked, assert_deferred, assert_one_build, at_candidate, at_merge, building, next,
        pull_number,
    },
    support::{
        Delivery, REPO,
        world::{WEBHOOK_SECRET, deliver},
    },
};

/// The requests to start a workflow on `main`, whether or not GitHub applied them.
fn build_requests(delivery: &Delivery) -> usize {
    delivery
        .world
        .github
        .calls()
        .iter()
        .filter(|call| call.endpoint == Endpoint::Dispatch && call.body["ref"] == "main")
        .count()
}

#[tokio::test]
async fn lost_dispatch_response_never_sends_twice() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_candidate(&delivery).await;
    let merged = delivery.main_tip();
    delivery.world.github.lose_response(Endpoint::Dispatch, 1);

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    let (claim, outcome) = next(&delivery, run, "candidate").await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    delivery.record_build(run, &merged).await;
    let (_, outcome) = next(&delivery, run, "candidate").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(build_requests(&delivery), 1);
    assert_one_build(&delivery, run, claim.iteration, &merged);
    assert_eq!(delivery.pairs(run).await, 1);
}

/// The request failed and no run shows: the outcome is unknown, so it is only read.
#[tokio::test]
async fn unanswered_dispatch_is_not_resent() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_candidate(&delivery).await;
    delivery.world.github.fail_next(Endpoint::Dispatch, 500);

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    let (claim, outcome) = next(&delivery, run, "candidate").await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    delivery.world.advance(3601);
    let (_, outcome) = next(&delivery, run, "candidate").await;
    assert_blocked(&delivery, run, &outcome, "candidate_timeout").await;
    assert_eq!(build_requests(&delivery), 1);
}

/// The owner's wait is longer than the candidate timeout and is not build time.
#[tokio::test]
async fn listing_failure_after_a_long_owner_wait_defers() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, false).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(&delivery, &claim, &outcome, "owner_merge_pending").await;
    delivery.world.advance(7200);
    delivery.world.github.merge(REPO, pull_number(&delivery));
    let (_, outcome) = next(&delivery, run, "merge").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    delivery.world.github.fail_next(Endpoint::WorkflowRuns, 502);

    let (claim, outcome) = next(&delivery, run, "candidate").await;

    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    assert_eq!(build_requests(&delivery), 0);
    let (claim, outcome) = next(&delivery, run, "candidate").await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    assert_one_build(&delivery, run, claim.iteration, &delivery.main_tip());
}

/// Nothing was sent, so the limit counts from the first execution of the step.
#[tokio::test]
async fn unreadable_listing_times_out_from_the_step_start() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_candidate(&delivery).await;
    delivery.world.github.fail_next(Endpoint::WorkflowRuns, 502);
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;

    delivery.world.advance(3601);
    delivery.world.github.fail_next(Endpoint::WorkflowRuns, 502);
    let (_, outcome) = next(&delivery, run, "candidate").await;

    assert_blocked(&delivery, run, &outcome, "candidate_timeout").await;
    assert_eq!(build_requests(&delivery), 0);
}

#[tokio::test]
async fn failed_build_blocks() {
    let delivery = Delivery::new().await;
    let run = building(&delivery).await;
    let sent = delivery.builds(run).remove(0);
    delivery
        .world
        .github
        .complete_run(REPO, sent.run_id, "failure");

    let (_, outcome) = next(&delivery, run, "candidate").await;

    assert_blocked(&delivery, run, &outcome, "candidate_build_failed").await;
    assert_eq!(delivery.pairs(run).await, 0);
}

#[tokio::test]
async fn missing_candidate_times_out() {
    let delivery = Delivery::new().await;
    let run = building(&delivery).await;
    let sent = delivery.builds(run).remove(0);
    delivery
        .world
        .github
        .complete_run(REPO, sent.run_id, "success");
    let (claim, outcome) = next(&delivery, run, "candidate").await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;

    delivery.world.advance(3601);
    let (_, outcome) = next(&delivery, run, "candidate").await;

    assert_blocked(&delivery, run, &outcome, "candidate_timeout").await;
    assert_eq!(delivery.pairs(run).await, 0);
}

#[tokio::test]
async fn refused_dispatch_blocks() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_candidate(&delivery).await;
    delivery.world.github.fail_next(Endpoint::Dispatch, 422);

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "candidate_dispatch_refused").await;
    assert_eq!(delivery.pairs(run).await, 0);
}

#[tokio::test]
async fn refused_pair_blocks() {
    let delivery = Delivery::new().await;
    let run = building(&delivery).await;
    delivery.record_build(run, &delivery.main_tip()).await;
    // A merged tree that the verdict did not verify.
    sqlx::query("UPDATE olympus.candidate_merge SET merged_tree_sha = repeat('f', 40)")
        .execute(&delivery.world.db.admin)
        .await
        .expect("change the merged tree");

    let (_, outcome) = next(&delivery, run, "candidate").await;

    assert_blocked(&delivery, run, &outcome, "pair_refused").await;
    assert_eq!(delivery.pairs(run).await, 0);
}

/// The webhook of the merged pull request.
fn merged_webhook(delivery: &Delivery) -> Vec<u8> {
    let pull = delivery.pull_requests().remove(0);
    let body: Value = json!({
        "action": "closed",
        "pull_request": {
            "number": pull_number(delivery),
            "state": "closed",
            "merged": true,
            "head": pull["head"],
            "base": pull["base"],
            "updated_at": pull["updated_at"],
        },
        "repository": {"full_name": REPO},
    });
    body.to_string().into_bytes()
}

#[tokio::test]
async fn repeated_webhook_changes_nothing() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    // Each step runs, loses its lease before it commits and runs again.
    delivery.reserve(&claim).await;
    let outcome = delivery.handle(&claim).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    delivery.lose_leases().await;
    let (_, outcome) = next(&delivery, run, "merge").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    let merged = delivery.main_tip();

    let (claim, outcome) = next(&delivery, run, "candidate").await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    delivery.record_build(run, &merged).await;
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "candidate");
    delivery.reserve(&claim).await;
    let outcome = delivery.handle(&claim).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    delivery.lose_leases().await;
    let (_, outcome) = next(&delivery, run, "candidate").await;
    assert_eq!(outcome.result, StepResult::Succeeded);

    let router = delivery.world.webhook_router();
    let body = merged_webhook(&delivery);
    let signature = sign(WEBHOOK_SECRET, &body);
    for id in ["merged-1", "merged-1", "merged-2"] {
        let (status, answer) = deliver(&router, "pull_request", id, &signature, body.clone()).await;
        assert!(status.is_success(), "{status} {answer}");
    }

    assert_eq!(delivery.claim(run).await.node_key, "approval");
    assert_eq!(delivery.merge_calls().len(), 1);
    assert_eq!(build_requests(&delivery), 1);
    assert_one_build(&delivery, run, claim.iteration, &merged);
    assert_eq!(delivery.pairs(run).await, 1);
}
