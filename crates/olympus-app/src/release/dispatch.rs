//! Ports of the dispatch of an approved deploy workflow.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{ids::StepId, workflow::operations::OperationState};
use uuid::Uuid;

use crate::reads::ReadError;

/// Exactly the four workflow inputs.
#[derive(Debug, Clone)]
pub struct DispatchRequest {
    pub target: String,
    pub image_digest: String,
    pub source_sha: String,
    pub approval_id: Uuid,
}

#[derive(Debug, Clone)]
pub struct WorkflowRunRef {
    pub run_id: String,
    pub status: String,
}

#[derive(Debug, thiserror::Error)]
pub enum DispatchError {
    #[error("the dispatch was refused: {0}")]
    Rejected(String),
    /// The request may have been applied.
    #[error("the outcome of the dispatch is unknown")]
    Unknown,
}

#[async_trait]
pub trait ReleaseDispatcher: Send + Sync {
    async fn dispatch(&self, req: &DispatchRequest) -> Result<(), DispatchError>;
    async fn find_run(&self, approval_id: Uuid) -> Result<Option<WorkflowRunRef>, DispatchError>;
}

#[derive(Debug, Clone)]
pub struct DeployOperation {
    pub id: Uuid,
    pub state: OperationState,
    pub request: DispatchRequest,
    /// Not expired, not revoked and the candidate is current.
    pub claimable: bool,
}

/// One approval with the repository and the workflow that release its target.
#[derive(Debug, Clone)]
pub struct DispatchTarget {
    /// As approved.
    pub request: DispatchRequest,
    pub repository: String,
    pub workflow_path: String,
    pub decided_at: DateTime<Utc>,
}

#[async_trait]
pub trait DispatchTargets: Send + Sync {
    /// `None` when there is no such approval.
    async fn target(&self, approval_id: Uuid) -> Result<Option<DispatchTarget>, ReadError>;
}

#[async_trait]
pub trait DeployOperations: Send + Sync {
    /// `None` when the step has no operation with a release approval.
    async fn load(&self, step: StepId) -> Result<Option<DeployOperation>, ReadError>;
    /// Only from `reserved`; false when another state won.
    async fn mark_uncertain(&self, id: Uuid) -> Result<bool, ReadError>;
    /// Only from `uncertain` and after the settle delay since the last send attempt; true
    /// gives the caller the next attempt.
    async fn claim_resend(&self, id: Uuid) -> Result<bool, ReadError>;
    /// Only from `uncertain`.
    async fn mark_dispatched(&self, id: Uuid) -> Result<(), ReadError>;
    /// Only from `uncertain`.
    async fn mark_failed(&self, id: Uuid, reason: &str) -> Result<(), ReadError>;
}
