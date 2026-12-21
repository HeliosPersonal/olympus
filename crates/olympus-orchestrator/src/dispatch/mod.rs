use crate::queue::QueueWorker;
use olympus_core::{
    domain::{
        actor::Actor,
        status::{NodeKind, StepStatus},
    },
    storage::claims::{Claim, ClaimError, ClaimRef},
    workflow::{
        graph::WorkflowGraph,
        operations::{self, OperationError},
        receipts::{self, ArtifactRef, CommitError, CommitOutcome, StepResult},
        signals::{self, SignalError},
        transitions::StepRow,
    },
};
use sqlx::Row;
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
    Claim(#[from] ClaimError),
    #[error(transparent)]
    Commit(#[from] CommitError),
    #[error(transparent)]
    Operation(#[from] OperationError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Signal(#[from] SignalError),
}
#[derive(Debug)]
pub enum DispatchOutcome {
    Idle,
    Claimed(Claim),
    Completed(CommitOutcome),
}
pub struct Dispatcher {
    pub queue: QueueWorker,
    pub executor: Arc<dyn StepExecutor>,
}
impl Dispatcher {
    pub async fn run_once(&self) -> Result<DispatchOutcome, DispatchError> {
        let Some(claim) = self.queue.poll_once().await? else {
            return Ok(DispatchOutcome::Idle);
        };
        if matches!(claim.node_kind, NodeKind::Human | NodeKind::Wait) {
            let mut conn = self.queue.pool.acquire().await?;
            signals::begin_wait(&mut conn, self.queue.clock.as_ref(), &claim).await?;
            return Ok(DispatchOutcome::Claimed(claim));
        }
        let _heartbeat = self.queue.start_heartbeat(&claim);
        if claim.node_kind == NodeKind::Operation {
            let row = sqlx::query("SELECT s.attempt_count,s.max_attempts,s.available_at,w.graph FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE s.id=$1").bind(claim.step_id.as_uuid()).fetch_one(&self.queue.pool).await?;
            let graph: WorkflowGraph = serde_json::from_value(row.try_get("graph")?)
                .map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            let config = graph
                .nodes
                .iter()
                .find(|node| node.key == claim.node_key)
                .map(|node| node.config.clone())
                .ok_or_else(|| sqlx::Error::Protocol("operation node missing from graph".into()))?;
            let kind = config
                .get("operation")
                .and_then(|v| v.as_str())
                .ok_or_else(|| sqlx::Error::Protocol("operation kind missing".into()))?;
            let step = StepRow {
                id: claim.step_id,
                project_id: claim.project_id,
                run_id: claim.run_id,
                node_key: claim.node_key.clone(),
                node_kind: claim.node_kind,
                iteration: claim.iteration,
                status: StepStatus::Claimed,
                fencing_token: claim.fencing_token,
                attempt_count: row.try_get("attempt_count")?,
                max_attempts: row.try_get("max_attempts")?,
                available_at: row.try_get("available_at")?,
            };
            let mut conn = self.queue.pool.acquire().await?;
            operations::reserve(
                &mut conn,
                self.queue.clock.as_ref(),
                &step,
                kind,
                config.clone(),
            )
            .await?;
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
        let receipt = receipts::StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result: body.result,
            artifacts: body.artifacts,
            detail: body.detail,
        };
        const MAX_COMMIT_ATTEMPTS: usize = 100;
        for attempt in 0..MAX_COMMIT_ATTEMPTS {
            match receipts::commit_result(
                &self.queue.pool,
                self.queue.clock.as_ref(),
                &actor,
                receipt.clone(),
            )
            .await
            {
                Ok(result) => return Ok(DispatchOutcome::Completed(result)),
                Err(CommitError::LockContended) if attempt + 1 < MAX_COMMIT_ATTEMPTS => {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(CommitError::LockContended.into())
    }
}
