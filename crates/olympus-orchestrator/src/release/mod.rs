//! Steps of a production release.

pub mod deploy;

use std::sync::Arc;

use async_trait::async_trait;
use olympus_app::{execution::Claim, release::dispatch::DeployOperations};
use olympus_domain::workflow::step_result::{FailureClass, StepResult};

use crate::dispatch::{StepExecutor, StepReceiptBody};

/// Why release mode cannot start. Holds a variable name, never a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseConfigError {
    InvalidValue(&'static str),
    Missing(&'static str),
    Invalid(&'static str),
}

/// Runs a step with a release operation on `deploy` and any other step on `inner`.
pub struct ReleaseExecutor {
    pub deploy: Arc<dyn StepExecutor>,
    pub operations: Arc<dyn DeployOperations>,
    pub inner: Arc<dyn StepExecutor>,
}

#[async_trait]
impl StepExecutor for ReleaseExecutor {
    async fn execute(&self, claim: &Claim) -> StepReceiptBody {
        match self.operations.load(claim.step_id).await {
            Ok(Some(_)) => self.deploy.execute(claim).await,
            Ok(None) => self.inner.execute(claim).await,
            Err(_) => StepReceiptBody {
                result: StepResult::Failed {
                    class: FailureClass::Transient,
                    message: "storage_error".into(),
                },
                artifacts: Vec::new(),
                detail: serde_json::json!({}),
            },
        }
    }
}

/// The parts of release mode.
pub struct Release {
    pub deploy: Arc<dyn StepExecutor>,
    pub operations: Arc<dyn DeployOperations>,
}

impl Release {
    pub fn wrap(self, inner: Arc<dyn StepExecutor>) -> Arc<dyn StepExecutor> {
        Arc::new(ReleaseExecutor {
            deploy: self.deploy,
            operations: self.operations,
            inner,
        })
    }
}
