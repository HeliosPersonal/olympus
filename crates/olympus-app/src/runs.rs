//! Port of the run commands: start, signal and the graph a decision is checked against.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::release::approval::ApprovalDenial;
use olympus_domain::{
    domain::{
        actor::Actor,
        status::{NodeKind, RunStatus, StepStatus},
    },
    ids::{ProjectId, RunId, StepId, TaskId, WorkflowRevisionId},
    workflow::{
        graph::WorkflowGraph,
        request_key::RequestKey,
        run_input::{Budget, RolePolicy, Route},
        signals::{RejectReason, SignalKind, SignalOutcome},
    },
};
use serde::{Deserialize, Serialize};

use crate::{execution::AdapterError, reads::ReadError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldError {
    pub field: String,
    pub reason: String,
}
#[derive(Debug, Clone)]
pub struct StartRunCommand {
    pub project_id: ProjectId,
    pub request_key: RequestKey,
    pub task_id: TaskId,
    pub expected_task_revision: i32,
    pub workflow_key: String,
    pub expected_workflow_revision: Option<i32>,
    pub source_revision: String,
    pub role_policy: RolePolicy,
    pub budget: Budget,
    pub route: Route,
    pub actor: Actor,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartRunOutput {
    pub run: RunView,
    pub steps: Vec<StepView>,
    pub replayed: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunView {
    pub id: RunId,
    pub project_id: ProjectId,
    pub task_id: TaskId,
    pub task_revision: i32,
    pub workflow_key: String,
    pub workflow_revision: i32,
    pub workflow_revision_id: WorkflowRevisionId,
    pub source_revision: String,
    pub semantics_version: i32,
    pub status: RunStatus,
    pub created_at: DateTime<Utc>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepView {
    pub id: StepId,
    pub node_key: String,
    pub node_kind: NodeKind,
    pub iteration: i32,
    pub status: StepStatus,
}
#[derive(Debug, Clone)]
pub struct NewSignal {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub node_key: String,
    pub iteration: Option<i32>,
    pub correlation_id: String,
    pub kind: SignalKind,
    pub source: Actor,
    pub payload: serde_json::Value,
}
/// Failure to start a run.
#[derive(Debug, thiserror::Error)]
pub enum StartRunError {
    #[error("validation")]
    Validation(Vec<FieldError>),
    #[error("task not found")]
    TaskNotFound,
    #[error("workflow not found")]
    WorkflowNotFound,
    #[error("stale task revision")]
    StaleTaskRevision { current: i32 },
    #[error("stale workflow revision")]
    StaleWorkflowRevision { current: i32 },
    #[error("key conflict")]
    KeyConflict,
    #[error("task cancelled")]
    TaskCancelled,
    #[error("a run of the task is live")]
    RunActive { run_id: RunId },
    /// Only an explicit task start refuses a state.
    #[error("invalid state: {0}")]
    InvalidState(&'static str),
    #[error("source revision unavailable")]
    SourceUnavailable,
    #[error("source revision differs from the current mirror head")]
    SourceMismatch,
    #[error("database unavailable")]
    Unavailable,
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(AdapterError),
}

/// Failure to record a signal.
#[derive(Debug, thiserror::Error)]
pub enum SignalError {
    #[error("signal rejected: {0:?}")]
    Rejected(RejectReason),
    #[error("payload too large")]
    PayloadTooLarge,
    /// A production approval that is not bound to the current candidate.
    #[error("approval denied: {0:?}")]
    Denied(ApprovalDenial),
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(AdapterError),
}

/// Commands on runs, one transaction each.
#[async_trait]
pub trait RunCommands: Send + Sync {
    async fn start(&self, command: StartRunCommand) -> Result<StartRunOutput, StartRunError>;
    /// `None` when the project has no such run.
    async fn workflow_graph(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<WorkflowGraph>, ReadError>;
    async fn record_signal(&self, signal: NewSignal) -> Result<SignalOutcome, SignalError>;
}
