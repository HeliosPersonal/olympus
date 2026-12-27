//! The CI step when the tool authorization refuses a call (T8). The only refusal that the step
//! tolerates is `PullRequestExists` for `pr_open`; any other one blocks the run.
//!
//! The refusals come from the tool ledger itself. A repository that changes during a run does
//! this: the push of the head went to the old one, so the new one has none. The step would push
//! again, so these cases give it the receipt of the old repository.

use olympus_app::{delivery::ports::DeliveryAdmin, execution::Claim};
use olympus_postgres::delivery::PgDeliveryAdmin;
use olympus_testkit::github::Endpoint;

use crate::{
    flow::transient,
    support::{Delivery, REPO, Run, actor, blocked, within},
};

const MOVED_REPO: &str = "acme/moved";

/// Lets the first attempt of `ci` fail at `endpoint` after its push, points the project at
/// another repository and gives the next attempt.
async fn moved_after_failure(delivery: &Delivery, endpoint: Endpoint) -> (Run, Claim) {
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "ci").await;
    delivery.world.github.fail_next(endpoint, 422);
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);

    let admin = PgDeliveryAdmin::new(delivery.world.db.app.clone(), delivery.world.clock.clone());
    let actor = actor();
    let moved = admin.set_repository(
        &actor,
        &delivery.world.slug,
        MOVED_REPO,
        "candidate-build.yml",
        None,
    );
    within("moving the repository", moved)
        .await
        .expect("set the repository");
    *delivery.faults.receipt_of.lock().expect("fault") = Some(REPO.to_owned());
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "ci");
    (run, claim)
}

/// `(operation, reason)` of every call of the run that the authorization refused.
async fn denials(delivery: &Delivery, run: Run) -> Vec<(String, String)> {
    let read = sqlx::query_as(
        "SELECT payload->>'operation', payload->>'reason' FROM olympus.audit_event \
         WHERE event_name = 'tool.operation.denied' AND payload->>'run_id' = $1",
    )
    .bind(run.id.to_string())
    .fetch_all(&delivery.world.db.admin);
    within("reading the denials", read)
        .await
        .expect("read the denials")
}

fn calls(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter()
        .map(|(operation, state)| ((*operation).to_owned(), (*state).to_owned()))
        .collect()
}

/// Handles the attempt and asserts that it blocked the run without reaching the provider.
async fn assert_blocks_as_denied(delivery: &Delivery, run: Run, claim: &Claim) {
    let before = delivery.tool_calls(run).await;
    let jobs = delivery.all_jobs(run);
    let mark = delivery.world.mark();

    let outcome = delivery.step_as_dispatched(claim).await;

    assert_eq!(outcome.result, blocked("tool_denied"));
    assert_eq!(delivery.count_kind(run, "tool_denied").await, 1);
    assert_eq!(
        delivery.run_state(run).await,
        ("blocked".to_owned(), Some("step_rejected".to_owned()))
    );
    // A refused call is not accepted, and nothing is sent.
    assert_eq!(delivery.tool_calls(run).await, before);
    delivery.world.assert_no_calls_since(mark, "a refused call");
    assert!(delivery.dispatches(run).is_empty());
    assert_eq!(delivery.all_jobs(run), jobs);
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn ci_start_denied_blocks_the_run() {
    let delivery = Delivery::new().await;
    let (run, claim) = moved_after_failure(&delivery, Endpoint::Dispatch).await;
    assert_eq!(
        delivery.tool_calls(run).await,
        calls(&[
            ("git_push", "succeeded"),
            ("pr_open", "succeeded"),
            ("ci_start", "failed"),
        ])
    );

    assert_blocks_as_denied(&delivery, run, &claim).await;

    assert_eq!(
        denials(&delivery, run).await,
        calls(&[("ci_start", "head_not_pushed")])
    );
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.pull_requests().len(), 1);
}

#[tokio::test]
async fn pr_open_denied_for_an_unpushed_head_blocks_the_run() {
    let delivery = Delivery::new().await;
    let (run, claim) = moved_after_failure(&delivery, Endpoint::PrCreate).await;
    assert_eq!(
        delivery.tool_calls(run).await,
        calls(&[("git_push", "succeeded"), ("pr_open", "failed")])
    );

    assert_blocks_as_denied(&delivery, run, &claim).await;

    assert_eq!(
        denials(&delivery, run).await,
        calls(&[("pr_open", "nothing_pushed")])
    );
    assert_eq!(delivery.pushes(), 1);
    assert!(delivery.pull_requests().is_empty());
}
