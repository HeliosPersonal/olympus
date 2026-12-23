//! The gates: they read what is stored, decide, and keep the decision. They call no provider
//! and start no Job.

use olympus_domain::{
    delivery::{
        BUDGET_EXHAUSTED, FindingLite, Gate, GateDecision, GateFacts, Route, VerdictInput,
        classify, decide_gate,
    },
    evidence::{ExitKind, VerdictRow},
    workflow::step_result::StepResult,
};
use serde_json::json;

use super::{
    DeliverySteps,
    ports::{CiReceipt, NewDecision},
    step::{Halt, StepOutcome, ledger, transient},
};
use crate::{execution::Claim, verification::CurrentVerdictError};

impl DeliverySteps {
    pub(super) async fn decided(&self, claim: &Claim) -> Result<Option<StepOutcome>, Halt> {
        let decision = self.ports.gates.decision(claim.step_id).await;
        let decision = decision.map_err(ledger)?;
        Ok(decision.map(|decision| StepOutcome::ended(decision.result)))
    }

    pub(super) async fn out_of_budget(&self, claim: &Claim) -> Result<StepOutcome, Halt> {
        let route = Route::BlockedBudget;
        let new = NewDecision {
            verdict_id: None,
            review_id: None,
            decision: GateDecision {
                result: route.result(),
                route,
                category: None,
                finding: route.finding(),
            },
            reason: BUDGET_EXHAUSTED.to_owned(),
            finding_detail: json!({}),
        };
        self.record_decision(claim, new).await
    }

    /// The verdict of the current brief and heads. A verdict that no longer matches them is
    /// not returned.
    async fn current_verdict(
        &self,
        claim: &Claim,
    ) -> Result<(VerdictInput, Option<VerdictRow>), Halt> {
        let current = self
            .ports
            .verification
            .reader()
            .current_passing_verdict(claim.project_id, claim.run_id)
            .await;
        match current {
            Ok(verdict) => Ok((VerdictInput::Passing, Some(verdict))),
            Err(CurrentVerdictError::Failed(verdict)) => {
                Ok((VerdictInput::Failing, Some(*verdict)))
            }
            Err(CurrentVerdictError::None) => Ok((VerdictInput::Missing, None)),
            Err(CurrentVerdictError::Invalidated(_)) => Ok((VerdictInput::Stale, None)),
            Err(CurrentVerdictError::Read(cause)) => Err(transient("verdict", &cause)),
        }
    }

    /// The CI receipt of exactly the commit that passed verification.
    async fn verified_ci(
        &self,
        claim: &Claim,
        input: VerdictInput,
        verdict: Option<&VerdictRow>,
    ) -> Result<Option<CiReceipt>, Halt> {
        let Some(verdict) = verdict.filter(|_| input == VerdictInput::Passing) else {
            return Ok(None);
        };
        let receipt = self.ports.agents.ci_receipt(claim.run_id).await;
        Ok(receipt
            .map_err(ledger)?
            .filter(|receipt| receipt.head_sha == verdict.composed_commit_sha))
    }

    pub(super) async fn gate_step(&self, claim: &Claim, gate: Gate) -> Result<StepOutcome, Halt> {
        let run = claim.run_id;
        let (input, verdict) = self.current_verdict(claim).await?;
        let findings: Vec<FindingLite> = self
            .ports
            .agents
            .oracle_findings(run)
            .await
            .map_err(ledger)?
            .into_iter()
            .map(|finding| FindingLite {
                kind: finding.kind,
                severity: finding.severity,
                responsible: finding.responsible,
            })
            .collect();
        let exits: Vec<ExitKind> = verdict
            .iter()
            .flat_map(|verdict| &verdict.checks)
            .map(|check| check.exit_kind)
            .collect();
        let review = match &verdict {
            Some(verdict) if gate == Gate::Tests => {
                self.ports.gates.review(verdict.id).await.map_err(ledger)?
            }
            _ => None,
        };
        let scope_change = self.ports.gates.scope_change_requested(run).await;
        let ci = match gate {
            Gate::Ci => self.verified_ci(claim, input, verdict.as_ref()).await?,
            Gate::Implementation | Gate::Tests => None,
        };
        let facts = GateFacts {
            scope_change: scope_change.map_err(ledger)?,
            classification: classify(input, &exits, &findings),
            qa_review_approved: review.as_ref().is_some_and(|review| review.approved),
            ci: ci.as_ref().map(|receipt| receipt.conclusion),
        };
        let decision = decide_gate(gate, &facts);
        let reason = match &decision.result {
            StepResult::GateFailed { reason } | StepResult::Rejected { reason } => reason.clone(),
            _ => "pass".to_owned(),
        };
        let finding_detail = match ci {
            Some(ci) => json!({"head_sha": ci.head_sha, "checks": ci.checks}),
            None => json!({"route": decision.route.as_str()}),
        };
        let new = NewDecision {
            verdict_id: verdict.map(|verdict| verdict.id),
            review_id: review.map(|review| review.id),
            decision,
            reason,
            finding_detail,
        };
        self.record_decision(claim, new).await
    }

    async fn record_decision(&self, claim: &Claim, new: NewDecision) -> Result<StepOutcome, Halt> {
        let stored = self.ports.gates.record_decision(claim, new).await;
        Ok(StepOutcome::ended(stored.map_err(ledger)?.result))
    }
}
