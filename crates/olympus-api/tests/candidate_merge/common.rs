//! What the cases of both steps drive and assert.

use olympus_app::{delivery::StepOutcome, execution::Claim};
use olympus_domain::workflow::step_result::StepResult;
use olympus_testkit::github::{Endpoint, FakeCall};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    flow::transient,
    support::{Delivery, REPO, Run, blocked},
};

impl Delivery {
    pub fn main_tip(&self) -> String {
        self.world
            .github
            .branch_tip(REPO, "main")
            .expect("main exists")
    }

    /// The merge requests that the fake received, of every run.
    pub fn merge_calls(&self) -> Vec<FakeCall> {
        let mut calls = self.world.github.calls();
        calls.retain(|call| call.endpoint == Endpoint::PrMerge);
        calls
    }

    /// The pair evidence records of the run.
    pub async fn pairs(&self, run: Run) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM olympus.release_evidence e \
             JOIN olympus.release_candidate c ON c.id = e.candidate_id \
             WHERE c.run_id = $1 AND e.kind = 'pair'",
        )
        .bind(run.id.as_uuid())
        .fetch_one(&self.world.db.admin)
        .await
        .expect("count the pairs")
    }
}

/// A run whose `merge` step is claimed and not yet run.
pub async fn at_merge(delivery: &Delivery, auto_merge: bool) -> (Run, Claim) {
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "merge").await;
    if auto_merge {
        delivery.enable_auto_merge().await;
    }
    (run, claim)
}

/// A run whose verified commit was merged and whose `candidate` step is claimed.
pub async fn at_candidate(delivery: &Delivery) -> (Run, Claim) {
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "candidate").await;
    (run, claim)
}

/// A run whose `candidate` step dispatched the build and waits for it.
pub async fn building(delivery: &Delivery) -> Run {
    let (run, claim) = at_candidate(delivery).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(delivery, &claim, &outcome, "candidate_pending").await;
    assert_eq!(delivery.builds(run).len(), 1);
    run
}

/// Claims the next step of the run, which has to be `node`, and runs it once.
pub async fn next(delivery: &Delivery, run: Run, node: &str) -> (Claim, StepOutcome) {
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, node);
    let outcome = delivery.step_as_dispatched(&claim).await;
    (claim, outcome)
}

/// The step waits for `cause`: it is ready again and no attempt is used up.
pub async fn assert_deferred(
    delivery: &Delivery,
    claim: &Claim,
    outcome: &StepOutcome,
    cause: &str,
) {
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    let step = delivery.step_row(claim).await;
    assert_eq!(step.status, "ready");
    assert_eq!(step.attempts_left, 3, "a deferral uses up no attempt");
    let last: String = sqlx::query_scalar(
        "SELECT cause FROM olympus.execution_history WHERE step_id = $1 \
         AND event_name = 'workflow.step.deferred' ORDER BY seq DESC LIMIT 1",
    )
    .bind(claim.step_id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the step was deferred");
    assert_eq!(last, cause);
}

/// The step is rejected and a blocking finding says why.
pub async fn assert_blocked(delivery: &Delivery, run: Run, outcome: &StepOutcome, kind: &str) {
    let expected: StepResult = blocked(kind);
    assert_eq!(outcome.result, expected);
    let found = delivery
        .findings(run)
        .await
        .into_iter()
        .find(|found| found.kind == kind)
        .unwrap_or_else(|| panic!("no finding {kind}"));
    assert_eq!(found.severity, "blocking");
}

pub fn pull_number(delivery: &Delivery) -> i32 {
    let pulls = delivery.pull_requests();
    assert_eq!(pulls.len(), 1, "{pulls:?}");
    i32::try_from(pulls[0]["number"].as_i64().expect("a number")).expect("small")
}

/// Exactly one build of the merged commit, with its three inputs, on `main`.
pub fn assert_one_build(delivery: &Delivery, run: Run, iteration: i32, merged: &str) {
    let builds = delivery.builds(run);
    assert_eq!(builds.len(), 1, "{builds:?}");
    assert_eq!(builds[0].workflow, "candidate-build.yml");
    let inputs: Value = json!(builds[0].inputs);
    assert_eq!(
        inputs,
        json!({
            "source_sha": merged,
            "olympus_run_id": run.id.to_string(),
            "olympus_operation_key":
                olympus_domain::tools::ci_input(run.id, "candidate", iteration, merged),
        })
    );
}

pub async fn candidates(delivery: &Delivery, run: Run) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM olympus.release_candidate WHERE run_id = $1")
        .bind(run.id.as_uuid())
        .fetch_one(&delivery.world.db.admin)
        .await
        .expect("count the candidates")
}

pub async fn step_id(delivery: &Delivery, run: Run, node: &str) -> Uuid {
    sqlx::query_scalar(
        "SELECT id FROM olympus.step WHERE run_id = $1 AND node_key = $2 \
         ORDER BY iteration DESC LIMIT 1",
    )
    .bind(run.id.as_uuid())
    .bind(node)
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the step")
}

/// A blocking finding of this instant, of a step or of the run.
pub async fn add_finding(delivery: &Delivery, run: Run, step: Option<Uuid>) {
    sqlx::query(
        "INSERT INTO olympus.finding (id, project_id, run_id, step_id, kind, severity, summary, \
         created_at) VALUES ($1, $2, $3, $4, 'fixture_defect', 'blocking', 'A defect.', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(delivery.project().as_uuid())
    .bind(run.id.as_uuid())
    .bind(step)
    .bind(delivery.world.now())
    .execute(&delivery.world.db.admin)
    .await
    .expect("insert a finding");
}

/// The head of the integration pull request is green, pending or red.
pub async fn set_checks(delivery: &Delivery, run: Run, checks: &[(&str, Option<&str>)]) {
    let head = delivery.verdict(run).await.composed;
    delivery.world.github.set_check_runs(REPO, &head, checks);
}
