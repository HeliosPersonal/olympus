//! What every step of the delivery does first, and how a step ends early.

use async_trait::async_trait;
use chrono::TimeDelta;
use olympus_domain::{
    delivery::BUDGET_EXHAUSTED,
    domain::{actor::Actor, status::NodeKind},
    workflow::{
        failure::FailureClass,
        roles::Role,
        step_result::{ArtifactRef, StepResult},
    },
};
use serde_json::{Value, json};

use super::{DeliverySteps, ports::DeliveryLedgerError};
use crate::execution::Claim;

/// What the receipt of a step holds.
#[derive(Debug, Clone)]
pub struct StepOutcome {
    pub result: StepResult,
    pub artifacts: Vec<ArtifactRef>,
    pub detail: Value,
}

impl StepOutcome {
    pub(super) fn succeeded(artifacts: Vec<ArtifactRef>) -> Self {
        Self {
            result: StepResult::Succeeded,
            artifacts,
            detail: json!({}),
        }
    }

    fn ended(result: StepResult) -> Self {
        Self {
            result,
            artifacts: Vec::new(),
            detail: json!({}),
        }
    }
}

/// Runs one claimed step. The caller keeps the lease alive meanwhile.
#[async_trait]
pub trait StepHandler: Send + Sync {
    async fn handle(&self, claim: &Claim) -> StepOutcome;
}

/// The result of a step that ends before it succeeds.
pub(super) struct Halt(pub(super) StepResult);

fn failed(class: FailureClass, message: &str) -> Halt {
    Halt(StepResult::Failed {
        class,
        message: message.to_owned(),
    })
}

pub(super) fn permanent(message: &str) -> Halt {
    failed(FailureClass::Permanent, message)
}

/// A failure that can pass. The cause is logged, the receipt names only what failed.
pub(super) fn transient(what: &'static str, cause: &dyn std::fmt::Display) -> Halt {
    tracing::warn!(what, %cause, "delivery step failed");
    failed(FailureClass::Transient, what)
}

pub(super) fn lease_lost() -> Halt {
    failed(FailureClass::Transient, "the claim is no longer live")
}

pub(super) fn ledger(cause: DeliveryLedgerError) -> Halt {
    match cause {
        DeliveryLedgerError::LeaseLost => lease_lost(),
        DeliveryLedgerError::Adapter(cause) => transient("delivery ledger", &cause),
    }
}

pub(super) fn actor(claim: &Claim) -> Actor {
    Actor::Orchestrator(claim.worker_id.clone())
}

impl DeliverySteps {
    /// Records why the step cannot go on and rejects it.
    pub(super) async fn block(&self, claim: &Claim, kind: &'static str) -> Halt {
        self.block_with(claim, kind, json!({})).await
    }

    pub(super) async fn block_with(
        &self,
        claim: &Claim,
        kind: &'static str,
        detail: Value,
    ) -> Halt {
        match self.ports.agents.record_blocker(claim, kind, detail).await {
            Ok(()) => Halt(StepResult::Rejected {
                reason: kind.to_owned(),
            }),
            Err(cause) => ledger(cause),
        }
    }

    /// Fails unless the claim is still the live one.
    pub(super) async fn require_live(&self, claim: &Claim) -> Result<(), Halt> {
        match self.ports.agents.claim_live(claim).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(lease_lost()),
            Err(cause) => Err(ledger(cause)),
        }
    }

    /// The budget of the run is checked before any Job or write.
    async fn run_step(&self, claim: &Claim) -> Result<StepOutcome, Halt> {
        let facts = self.ports.agents.run_facts(claim).await.map_err(ledger)?;
        let budget = i64::try_from(facts.max_wall_clock_ms)
            .ok()
            .and_then(TimeDelta::try_milliseconds)
            .unwrap_or(TimeDelta::MAX);
        if self.clock.now() - facts.created_at >= budget {
            return Err(Halt(StepResult::Rejected {
                reason: BUDGET_EXHAUSTED.to_owned(),
            }));
        }
        let Some(node) = facts.graph.nodes.iter().find(|n| n.key == claim.node_key) else {
            return Err(permanent("unknown node"));
        };
        match node.kind {
            NodeKind::Agent => {
                let role = node.role.as_deref().unwrap_or_default();
                let role: Role = role.parse().map_err(|_| permanent("unknown role"))?;
                self.agent_step(claim, &facts, role).await
            }
            // Verification, the gates and CI are not composed into this handler yet.
            _ => Err(permanent("not composed")),
        }
    }
}

#[async_trait]
impl StepHandler for DeliverySteps {
    async fn handle(&self, claim: &Claim) -> StepOutcome {
        match self.run_step(claim).await {
            Ok(outcome) => outcome,
            Err(Halt(result)) => StepOutcome::ended(result),
        }
    }
}
