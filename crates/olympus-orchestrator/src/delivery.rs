//! Runs the steps of the agent delivery for the dispatcher. No binary composes it yet.

use std::sync::Arc;

use olympus_app::{
    delivery::{StepHandler, ports::AgentLedger},
    execution::Claim,
};
use olympus_domain::{
    domain::status::NodeKind,
    workflow::{
        roles::Role,
        step_result::{FailureClass, StepResult},
    },
};

use crate::dispatch::{StepExecutor, StepReceiptBody};

pub struct DeliveryExecutor {
    pub handler: Arc<dyn StepHandler>,
}

/// Route only delivery nodes to the delivery handler, keeping the configured fallback.
pub struct DeliveryRouter {
    pub ledger: Arc<dyn AgentLedger>,
    pub delivery: Arc<dyn StepExecutor>,
    pub fallback: Arc<dyn StepExecutor>,
}

#[async_trait::async_trait]
impl StepExecutor for DeliveryRouter {
    async fn execute(&self, claim: &Claim) -> StepReceiptBody {
        let facts = match self.ledger.run_facts(claim).await {
            Ok(facts) => facts,
            Err(_) => {
                return StepReceiptBody {
                    result: StepResult::Failed {
                        class: FailureClass::Transient,
                        message: "delivery routing unavailable".into(),
                    },
                    artifacts: Vec::new(),
                    detail: serde_json::json!({}),
                };
            }
        };
        let delivery = facts
            .graph
            .nodes
            .iter()
            .find(|node| node.key == claim.node_key)
            .is_some_and(|node| match node.kind {
                NodeKind::Agent => node
                    .role
                    .as_deref()
                    .is_some_and(|role| role.parse::<Role>().is_ok()),
                NodeKind::Gate => matches!(
                    node.key.as_str(),
                    "gate_implementation" | "gate_tests" | "ci_gate"
                ),
                NodeKind::Operation => matches!(
                    node.config["operation"].as_str(),
                    Some("paired_verification" | "ci" | "merge" | "candidate_build")
                ),
                _ => false,
            });
        if delivery {
            self.delivery.execute(claim).await
        } else {
            self.fallback.execute(claim).await
        }
    }
}

#[async_trait::async_trait]
impl StepExecutor for DeliveryExecutor {
    async fn execute(&self, claim: &Claim) -> StepReceiptBody {
        let outcome = self.handler.handle(claim).await;
        StepReceiptBody {
            result: outcome.result,
            artifacts: outcome.artifacts,
            detail: outcome.detail,
        }
    }
}
