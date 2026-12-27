//! The paired verification step. The verification service composes, checks and stores the
//! verdict; this maps how it ended to the step.

use olympus_domain::{evidence::VerdictOutcome, workflow::step_result::StepResult};
use serde_json::json;

use super::{
    DeliverySteps,
    ports::RunFacts,
    step::{Halt, StepOutcome, actor, permanent, transient},
};
use crate::{
    execution::Claim,
    verification::{VerifyError, ports::CheckRunnerError},
};

impl DeliverySteps {
    pub(super) async fn verify_step(
        &self,
        claim: &Claim,
        facts: &RunFacts,
    ) -> Result<StepOutcome, Halt> {
        let verified = self
            .ports
            .verification
            .verify_pair(&actor(claim), claim)
            .await;
        let rejected = |reason: &str| {
            Err(Halt(StepResult::Rejected {
                reason: reason.to_owned(),
            }))
        };
        match verified {
            // A failed verdict succeeds the step: the gates decide where it goes.
            Ok(verdict) if verdict.outcome != VerdictOutcome::Environment => {
                let mut outcome = StepOutcome::succeeded(Vec::new());
                outcome.detail = json!({"verdict_id": verdict.id});
                Ok(outcome)
            }
            Ok(_) => Err(self
                .environment(claim, facts, &"the checks did not run")
                .await),
            // Another attempt would make the same bundle or lack the same commit.
            Err(VerifyError::Runner(CheckRunnerError::BundleTooLarge)) => {
                Err(self.block(claim, "bundle_too_large").await)
            }
            Err(VerifyError::ComposedLost) => Err(self.block(claim, "composed_commit_lost").await),
            Err(cause @ VerifyError::Runner(_)) => {
                Err(self.environment(claim, facts, &cause).await)
            }
            // The verification has recorded the finding of each of these.
            Err(VerifyError::MissingContribution(_)) => rejected("missing_contribution"),
            Err(VerifyError::MergeConflict(_)) => rejected("merge_conflict"),
            Err(VerifyError::ScopeViolation(..)) => rejected("scope_violation"),
            Err(VerifyError::QaTampering(_)) => rejected("qa_tampering"),
            Err(VerifyError::StaleCriteria { .. }) => rejected("stale_criteria"),
            Err(VerifyError::BaseMismatch(_)) => rejected("base_mismatch"),
            Err(VerifyError::UnknownCommit(_)) => rejected("unknown_commit"),
            Err(VerifyError::NotDescendant(_)) => rejected("not_descendant"),
            Err(VerifyError::TooLarge(_)) => rejected("too_large"),
            Err(
                cause @ (VerifyError::ContextPack(_)
                | VerifyError::BadReport(_)
                | VerifyError::RunNotFound),
            ) => Err(permanent(&cause.to_string())),
            Err(cause) => Err(transient("verification", &cause)),
        }
    }

    /// Checks that could not run are tried again, and block the run at the last attempt.
    async fn environment(
        &self,
        claim: &Claim,
        facts: &RunFacts,
        cause: &(dyn std::fmt::Display + Sync),
    ) -> Halt {
        if claim.attempt_no < facts.step_max_attempts {
            return transient("verification environment", cause);
        }
        self.block(claim, "environment_limit").await
    }
}
