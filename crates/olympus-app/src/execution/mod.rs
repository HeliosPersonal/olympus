//! Ports of workflow execution: claiming work, advancing steps and housekeeping.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::{AttemptId, ProjectId, RunId, StepId},
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::step_result::{CommitOutcome, StepReceipt},
};

/// A step leased to a worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub step_id: StepId,
    pub run_id: RunId,
    pub project_id: ProjectId,
    pub node_key: String,
    pub node_kind: NodeKind,
    pub iteration: i32,
    pub attempt_id: AttemptId,
    pub attempt_no: i32,
    pub fencing_token: i64,
    pub worker_id: String,
    pub lease_expires_at: DateTime<Utc>,
}

/// Result of renewing a lease.
#[derive(Debug, Clone)]
pub struct HeartbeatOutcome {
    pub cancel_requested: bool,
    pub lease_expires_at: DateTime<Utc>,
}

/// Error of the adapter behind a port.
pub type AdapterError = Box<dyn std::error::Error + Send + Sync>;

/// Failure of an execution port. The message is the adapter error's own.
#[derive(Debug, thiserror::Error)]
pub enum ExecutionError {
    /// The claim is no longer the current one.
    #[error(transparent)]
    Stale(AdapterError),
    #[error(transparent)]
    LeaseExpired(AdapterError),
    /// The write lost a lock race and may be retried.
    #[error(transparent)]
    LockContended(AdapterError),
    #[error(transparent)]
    Other(AdapterError),
}

/// Leases of ready steps.
#[async_trait]
pub trait WorkQueue: Send + Sync {
    async fn claim_next(
        &self,
        worker_id: &str,
        cfg: &ClaimConfig,
    ) -> Result<Option<Claim>, ExecutionError>;

    async fn heartbeat(
        &self,
        claim: &ClaimRef,
        cfg: &ClaimConfig,
    ) -> Result<HeartbeatOutcome, ExecutionError>;

    async fn reclaim_expired(
        &self,
        worker_id: &str,
        cfg: &ClaimConfig,
    ) -> Result<Vec<StepId>, ExecutionError>;
}

/// Writes that advance a claimed step, one transaction each.
#[async_trait]
pub trait StepEngine: Send + Sync {
    async fn begin_wait(&self, claim: &Claim) -> Result<(), ExecutionError>;

    async fn reserve_operation(&self, claim: &Claim) -> Result<(), ExecutionError>;

    async fn commit_result(
        &self,
        actor: &Actor,
        receipt: StepReceipt,
    ) -> Result<CommitOutcome, ExecutionError>;
}

/// Time-driven upkeep of runs.
#[async_trait]
pub trait Housekeeping: Send + Sync {
    /// Fires at most `limit` due timers and returns how many fired.
    async fn fire_due_timers(&self, limit: i64) -> Result<usize, ExecutionError>;

    /// Cancels runs past their grace deadline and returns how many.
    async fn enforce_deadlines(&self) -> Result<usize, ExecutionError>;
}
