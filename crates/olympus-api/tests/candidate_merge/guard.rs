//! What must hold at the moment of a write: the merge timeout after a sent request, the live
//! claim of a running run, and what happens while the step reads.

use std::{collections::BTreeMap, sync::Arc};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    delivery::{
        DeliverySettings, DeliverySteps, StepHandler, StepOutcome,
        candidate::{MainRun, MergeApi, MergePull},
    },
    execution::Claim,
    tasks::TaskBoard,
    tools::{GithubError, InstallationToken},
};
use olympus_domain::{redact::Redactor, workflow::step_result::StepResult};
use olympus_testkit::github::Endpoint;

use crate::{
    common::{
        assert_blocked, assert_deferred, at_candidate, at_merge, next, pull_number, set_checks,
    },
    faults::{Gate, Stop, stop_at},
    flow::transient,
    support::{Delivery, Limits, REPO, Run, actor, within},
};

/// The real GitHub adapter, which can wait after one of its two reads.
struct Paused {
    real: Arc<dyn MergeApi>,
    after_pull: Stop,
    after_runs: Stop,
}

#[async_trait]
impl MergeApi for Paused {
    async fn merge_pull(
        &self,
        token: &InstallationToken,
        number: i32,
    ) -> Result<MergePull, GithubError> {
        let read = self.real.merge_pull(token, number).await;
        self.after_pull.pass().await;
        read
    }

    async fn merge(
        &self,
        token: &InstallationToken,
        number: i32,
        head_sha: &str,
    ) -> Result<(), GithubError> {
        self.real.merge(token, number, head_sha).await
    }

    async fn commit_tree(
        &self,
        token: &InstallationToken,
        sha: &str,
    ) -> Result<String, GithubError> {
        self.real.commit_tree(token, sha).await
    }

    async fn dispatch_on_main(
        &self,
        token: &InstallationToken,
        workflow_file: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<(), GithubError> {
        self.real
            .dispatch_on_main(token, workflow_file, inputs)
            .await
    }

    async fn main_runs(
        &self,
        token: &InstallationToken,
        workflow_file: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<MainRun>, GithubError> {
        let read = self.real.main_runs(token, workflow_file, since).await;
        self.after_runs.pass().await;
        read
    }
}

fn paused(delivery: &Delivery) -> Arc<Paused> {
    Arc::new(Paused {
        real: delivery.candidate_ports().github,
        after_pull: Stop::default(),
        after_runs: Stop::default(),
    })
}

/// Runs the step until it waits at the gate, does `meanwhile` and lets it end. Nothing is
/// committed.
async fn interrupted(
    delivery: &Delivery,
    claim: &Claim,
    github: Arc<Paused>,
    gate: Arc<Gate>,
    meanwhile: impl Future<Output = ()>,
) -> StepOutcome {
    delivery.reserve(claim).await;
    let mut ports = delivery.ports(Limits::default());
    ports.candidate.github = github;
    let redactor = Redactor {
        registry: delivery.world.registry.clone(),
    };
    let steps = DeliverySteps::new(
        ports,
        DeliverySettings::default(),
        redactor,
        delivery.world.clock.clone(),
    );
    let mut work = Box::pin(steps.handle(claim));
    within("the read before the gate", stop_at(&gate, &mut work)).await;
    meanwhile.await;
    gate.release();
    within("the interrupted step", work).await
}

async fn cancel(delivery: &Delivery, run: Run) {
    delivery
        .board()
        .cancel_run(delivery.project(), run.id, "no longer wanted", &actor())
        .await
        .expect("cancel the run");
}

/// The merge request may have been applied: whatever time passed, the step ends by reading it.
async fn assert_confirmed(delivery: &Delivery, run: Run, claim: &Claim, outcome: StepOutcome) {
    if transient(&outcome.result) {
        assert_deferred(delivery, claim, &outcome, "merge_pending").await;
        let (_, outcome) = next(delivery, run, "merge").await;
        assert_eq!(outcome.result, StepResult::Succeeded);
    } else {
        assert_eq!(outcome.result, StepResult::Succeeded);
    }
}

/// A run whose `merge` step waited 2000 seconds for the owner and is then Olympus's.
async fn handed_over_late(delivery: &Delivery) -> Run {
    let (run, claim) = at_merge(delivery, false).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(delivery, &claim, &outcome, "owner_merge_pending").await;
    delivery.world.advance(2000);
    delivery.enable_auto_merge().await;
    run
}

#[tokio::test]
async fn lost_merge_response_after_a_long_owner_wait_is_confirmed() {
    let delivery = Delivery::new().await;
    let run = handed_over_late(&delivery).await;
    delivery.world.github.lose_response(Endpoint::PrMerge, 1);

    let claim = delivery.claim(run).await;
    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_confirmed(&delivery, run, &claim, outcome).await;
    assert_eq!(delivery.merge_calls().len(), 1);
}

#[tokio::test]
async fn lost_merge_response_past_the_merge_timeout_is_confirmed() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    set_checks(&delivery, run, &[("in_progress", None)]).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(&delivery, &claim, &outcome, "merge_pending").await;
    delivery.world.advance(1801);
    set_checks(&delivery, run, &[("completed", Some("success"))]).await;
    delivery.world.github.lose_response(Endpoint::PrMerge, 1);

    let claim = delivery.claim(run).await;
    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_confirmed(&delivery, run, &claim, outcome).await;
    assert_eq!(delivery.merge_calls().len(), 1);
}

#[tokio::test]
async fn merge_timeout_counts_from_when_the_merge_became_olympus() {
    let delivery = Delivery::new().await;
    let run = handed_over_late(&delivery).await;
    set_checks(&delivery, run, &[("in_progress", None)]).await;

    let (claim, outcome) = next(&delivery, run, "merge").await;

    assert_deferred(&delivery, &claim, &outcome, "merge_pending").await;
    delivery.world.advance(1801);
    let (_, outcome) = next(&delivery, run, "merge").await;
    assert_blocked(&delivery, run, &outcome, "merge_timeout").await;
    assert_eq!(delivery.merge_calls(), []);
}

/// Cancels the run, or lets the lease end, after the step read the pull request.
async fn no_merge_when(cancelled: bool) {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let github = paused(&delivery);
    let gate = github.after_pull.arm();

    let outcome = interrupted(&delivery, &claim, github, gate, async {
        if cancelled {
            cancel(&delivery, run).await;
        } else {
            delivery.world.advance(601);
        }
    })
    .await;

    assert_eq!(delivery.merge_calls(), [], "{:?}", outcome.result);
    assert_eq!(delivery.main_tip(), delivery.world.main);
}

#[tokio::test]
async fn cancelled_run_does_not_merge() {
    no_merge_when(true).await;
}

#[tokio::test]
async fn lost_lease_does_not_merge() {
    no_merge_when(false).await;
}

/// Whether the build of the run counts as sent, and the requests to start it.
async fn build_state(delivery: &Delivery, run: Run) -> (bool, usize) {
    let claimed: bool = sqlx::query_scalar(
        "SELECT build_sent_at IS NOT NULL FROM olympus.candidate_merge WHERE run_id = $1",
    )
    .bind(run.id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the merge record");
    (claimed, delivery.builds(run).len())
}

/// Cancels the run, or lets the lease end, after the step listed the runs.
async fn no_build_when(cancelled: bool) {
    let delivery = Delivery::new().await;
    let (run, claim) = at_candidate(&delivery).await;
    let github = paused(&delivery);
    let gate = github.after_runs.arm();

    let outcome = interrupted(&delivery, &claim, github, gate, async {
        if cancelled {
            cancel(&delivery, run).await;
        } else {
            delivery.world.advance(601);
        }
    })
    .await;

    assert_eq!(
        build_state(&delivery, run).await,
        (false, 0),
        "{:?}",
        outcome.result
    );
}

#[tokio::test]
async fn cancelled_run_claims_no_build() {
    no_build_when(true).await;
}

#[tokio::test]
async fn lost_lease_claims_no_build() {
    no_build_when(false).await;
}

/// Another execution claimed the build after this one read the record.
#[tokio::test]
async fn build_claimed_elsewhere_sends_nothing() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_candidate(&delivery).await;
    let github = paused(&delivery);
    let gate = github.after_runs.arm();

    let outcome = interrupted(&delivery, &claim, github, gate, async {
        sqlx::query("UPDATE olympus.candidate_merge SET build_sent_at = $1")
            .bind(delivery.world.now())
            .execute(&delivery.world.db.admin)
            .await
            .expect("claim the build");
    })
    .await;

    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_eq!(build_state(&delivery, run).await, (true, 0));
}

#[tokio::test]
async fn owner_merge_during_the_step_is_confirmed() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let number = pull_number(&delivery);
    let github = paused(&delivery);
    let gate = github.after_pull.arm();

    let outcome = interrupted(&delivery, &claim, github, gate, async {
        delivery.world.github.merge(REPO, number);
    })
    .await;

    delivery.commit_outcome(&claim, &outcome).await;
    assert_confirmed(&delivery, run, &claim, outcome).await;
    assert_eq!(delivery.merge_calls(), []);
}
