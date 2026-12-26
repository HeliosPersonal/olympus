//! The `deploy` step: dispatches an approved release at most once, then watches its operation.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use olympus_app::{
    execution::Claim,
    release::dispatch::{DeployOperation, DeployOperations, DispatchError, ReleaseDispatcher},
};
use olympus_domain::{
    ids::StepId,
    workflow::{
        operations::OperationState,
        step_result::{FailureClass, StepResult},
    },
};

use crate::dispatch::{StepExecutor, StepReceiptBody};

pub const DEPLOY_POLL_MS: u64 = 5_000;
pub const DEPLOY_WAIT_MS: u64 = 1_200_000;

/// Why the step did not succeed.
type Failure = (FailureClass, &'static str);

fn permanent(message: &'static str) -> Failure {
    (FailureClass::Permanent, message)
}

fn transient(message: &'static str) -> Failure {
    (FailureClass::Transient, message)
}

pub struct DeployExecutor {
    pub dispatcher: Arc<dyn ReleaseDispatcher>,
    pub operations: Arc<dyn DeployOperations>,
    pub poll: Duration,
    pub wait: Duration,
}

impl DeployExecutor {
    async fn load(&self, step: StepId) -> Result<DeployOperation, Failure> {
        self.operations
            .load(step)
            .await
            .map_err(|_| transient("storage_error"))?
            .ok_or(permanent("approval_missing"))
    }

    /// Sends an `uncertain` operation. An unknown answer leaves it so.
    async fn send(&self, operation: &DeployOperation) -> Result<(), Failure> {
        let storage = |_| transient("storage_error");
        match self.dispatcher.dispatch(&operation.request).await {
            Ok(()) => self
                .operations
                .mark_dispatched(operation.id)
                .await
                .map_err(storage),
            Err(DispatchError::Rejected(_)) => {
                self.operations
                    .mark_failed(operation.id, "dispatch_rejected")
                    .await
                    .map_err(storage)?;
                Err(permanent("dispatch_rejected"))
            }
            Err(DispatchError::Unknown) => Ok(()),
        }
    }

    /// The intent is stored before the send, so a crash never causes a blind second dispatch.
    async fn start(&self, step: StepId) -> Result<(), Failure> {
        let storage = |_| transient("storage_error");
        let mut operation = self.load(step).await?;
        if operation.state == OperationState::Reserved {
            if !operation.claimable {
                return Err(permanent("approval_not_claimable"));
            }
            if self
                .operations
                .mark_uncertain(operation.id)
                .await
                .map_err(storage)?
            {
                return self.send(&operation).await;
            }
            operation = self.load(step).await?;
        }
        if operation.state != OperationState::Uncertain {
            return Ok(());
        }
        let found = self
            .dispatcher
            .find_run(operation.request.approval_id)
            .await
            .map_err(|_| transient("dispatch_lookup_failed"))?;
        if found.is_some() {
            self.operations
                .mark_dispatched(operation.id)
                .await
                .map_err(storage)
        } else if !self
            .operations
            .claim_resend(operation.id)
            .await
            .map_err(storage)?
        {
            // The run of the last send may not be listed yet.
            Ok(())
        } else if operation.claimable {
            self.send(&operation).await
        } else {
            self.operations
                .mark_failed(operation.id, "approval_not_claimable")
                .await
                .map_err(storage)?;
            Err(permanent("approval_not_claimable"))
        }
    }

    /// Reads the operation every `poll`, a fixed number of times.
    async fn watch(&self, step: StepId) -> Result<(), Failure> {
        let polls = self.wait.as_millis() / self.poll.as_millis().max(1);
        for poll in 0..=polls {
            match self.load(step).await?.state {
                OperationState::Confirmed => return Ok(()),
                OperationState::Failed => return Err(permanent("deploy_failed")),
                _ if poll < polls => tokio::time::sleep(self.poll).await,
                _ => {}
            }
        }
        Err(transient("deploy_not_confirmed"))
    }

    async fn deploy(&self, step: StepId) -> Result<(), Failure> {
        self.start(step).await?;
        self.watch(step).await
    }
}

#[async_trait]
impl StepExecutor for DeployExecutor {
    async fn execute(&self, claim: &Claim) -> StepReceiptBody {
        let result = match self.deploy(claim.step_id).await {
            Ok(()) => StepResult::Succeeded,
            Err((class, message)) => StepResult::Failed {
                class,
                message: message.into(),
            },
        };
        StepReceiptBody {
            result,
            artifacts: Vec::new(),
            detail: serde_json::json!({}),
        }
    }
}
