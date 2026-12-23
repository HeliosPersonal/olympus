//! Runs the steps of the agent delivery for the dispatcher. No binary composes it yet.

use std::sync::Arc;

use olympus_app::{delivery::StepHandler, execution::Claim};

use crate::dispatch::{StepExecutor, StepReceiptBody};

pub struct DeliveryExecutor {
    pub handler: Arc<dyn StepHandler>,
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
