use crate::queue::QueueWorker;
use olympus_app::execution::{Claim, ExecutionError, StepEngine};
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    storage::claims::ClaimRef,
    workflow::step_result::{ArtifactRef, CommitOutcome, StepReceipt, StepResult},
};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct StepReceiptBody {
    pub result: StepResult,
    pub artifacts: Vec<ArtifactRef>,
    pub detail: serde_json::Value,
}
#[async_trait::async_trait]
pub trait StepExecutor: Send + Sync {
    async fn execute(&self, claim: &Claim) -> StepReceiptBody;
}
#[derive(Debug, thiserror::Error)]
pub enum DispatchError {
    #[error(transparent)]
    Execution(#[from] ExecutionError),
}
#[derive(Debug)]
pub enum DispatchOutcome {
    Idle,
    Claimed(Claim),
    Completed(CommitOutcome),
}
pub struct Dispatcher {
    pub queue: QueueWorker,
    pub engine: Arc<dyn StepEngine>,
    pub executor: Arc<dyn StepExecutor>,
}
impl Dispatcher {
    pub async fn run_once(&self) -> Result<DispatchOutcome, DispatchError> {
        let Some(claim) = self.queue.poll_once().await? else {
            return Ok(DispatchOutcome::Idle);
        };
        if matches!(claim.node_kind, NodeKind::Human | NodeKind::Wait) {
            self.engine.begin_wait(&claim).await?;
            return Ok(DispatchOutcome::Claimed(claim));
        }
        let _heartbeat = self.queue.start_heartbeat(&claim);
        if claim.node_kind == NodeKind::Operation {
            self.engine.reserve_operation(&claim).await?;
        }
        let body = if claim.node_kind == NodeKind::Join {
            StepReceiptBody {
                result: StepResult::Succeeded,
                artifacts: vec![],
                detail: serde_json::json!({}),
            }
        } else {
            self.executor.execute(&claim).await
        };
        let actor = Actor::Orchestrator(self.queue.worker_id.clone());
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result: body.result,
            artifacts: body.artifacts,
            detail: body.detail,
        };
        const MAX_COMMIT_ATTEMPTS: usize = 100;
        let mut attempt = 1;
        loop {
            match self.engine.commit_result(&actor, receipt.clone()).await {
                Ok(result) => return Ok(DispatchOutcome::Completed(result)),
                Err(ExecutionError::LockContended(_)) if attempt < MAX_COMMIT_ATTEMPTS => {
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
}
