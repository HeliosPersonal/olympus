//! Storage ports of the tool grants, the tool calls and the pull request records.

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
    tools::{InvalidPattern, OperationRole, PullRequestStatus, ToolDenied, ToolGrant, ToolRequest},
};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{github::PullRequestInfo, operations::OperationLedger};
use crate::execution::{AdapterError, Claim};

#[derive(Debug, thiserror::Error)]
#[error("tool ledger: {0}")]
pub struct ToolLedgerError(pub AdapterError);

#[derive(Debug, thiserror::Error)]
pub enum GrantError {
    #[error("the claim is no longer live")]
    LeaseLost,
    #[error("the repository is not an owner and a name")]
    InvalidRepository,
    #[error("the lifetime is not between 60 seconds and 4 hours")]
    TtlOutOfRange,
    #[error("the project has no protected paths")]
    NoProtectedPaths,
    #[error("the attempt has a grant for another role or repository")]
    Conflict,
    #[error("tool ledger: {0}")]
    Adapter(AdapterError),
}

#[derive(Debug, thiserror::Error)]
pub enum ProtectError {
    #[error(transparent)]
    InvalidPattern(InvalidPattern),
    #[error("tool ledger: {0}")]
    Adapter(AdapterError),
}

/// An accepted call and what the step says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
    pub node_key: String,
    pub iteration: i32,
    pub source_revision: String,
    /// The redacted request.
    pub request: ToolRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submission {
    Accepted(Uuid),
    /// The same request was submitted before.
    Existing {
        id: Uuid,
        state: String,
    },
    Denied(ToolDenied),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    Call(Box<ToolCall>),
    Denied { id: Uuid, denied: ToolDenied },
}

/// What GitHub acknowledged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteResult {
    Pushed {
        branch: String,
        head_sha: String,
    },
    Opened(PullRequestInfo),
    Updated(PullRequestInfo),
    CiStarted {
        operation_key: String,
        workflow_run_id: Option<u64>,
    },
}

impl WriteResult {
    pub fn to_json(&self) -> Value {
        match self {
            Self::Pushed { branch, head_sha } => json!({"branch": branch, "sha": head_sha}),
            Self::Opened(info) | Self::Updated(info) => {
                json!({"number": info.number, "url": info.url})
            }
            Self::CiStarted {
                operation_key,
                workflow_run_id,
            } => json!({"operation_key": operation_key, "workflow_run_id": workflow_run_id}),
        }
    }
}

/// Grants, accepted calls and their outcomes.
#[async_trait]
pub trait ToolLedger: OperationLedger {
    /// Returns the grant of the attempt when it has one for the same role and repository.
    async fn issue_grant(
        &self,
        actor: &Actor,
        claim: &Claim,
        role: OperationRole,
        repository: &str,
        ttl: TimeDelta,
    ) -> Result<ToolGrant, GrantError>;

    /// Returns whether the grant was active.
    async fn revoke_grant(
        &self,
        actor: &Actor,
        project: ProjectId,
        grant: Uuid,
    ) -> Result<bool, ToolLedgerError>;

    /// Returns whether the pattern is new.
    async fn protect_path(
        &self,
        actor: &Actor,
        project: ProjectId,
        pattern: &str,
    ) -> Result<bool, ProtectError>;

    /// Sorted.
    async fn protected_patterns(&self, project: ProjectId) -> Result<Vec<String>, ToolLedgerError>;

    /// Checks and stores a request. A denial leaves only an audit event.
    async fn submit(
        &self,
        actor: &Actor,
        claim: &Claim,
        request: &ToolRequest,
    ) -> Result<Submission, ToolLedgerError>;

    /// Takes the oldest accepted call, so that no one else performs it.
    async fn take_next(&self, actor: &Actor) -> Result<Option<Taken>, ToolLedgerError>;

    async fn deny(
        &self,
        actor: &Actor,
        call: &ToolCall,
        denied: &ToolDenied,
    ) -> Result<(), ToolLedgerError>;

    async fn complete(
        &self,
        actor: &Actor,
        call: &ToolCall,
        result: &WriteResult,
        flagged: &[String],
    ) -> Result<(), ToolLedgerError>;

    async fn fail(
        &self,
        actor: &Actor,
        call: &ToolCall,
        reason: &'static str,
    ) -> Result<(), ToolLedgerError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuePullRequest {
    pub id: Uuid,
    pub repository: String,
    pub number: i32,
    /// The revision of the row when it was found due.
    pub revision: i64,
}

/// The pull request rows as reconciliation reads and writes them.
#[async_trait]
pub trait PullRequestRecords: Send + Sync {
    async fn due(&self, limit: i64) -> Result<Vec<DuePullRequest>, ToolLedgerError>;

    /// Writes only while the row still has `revision`, so that a newer writer wins. Returns
    /// whether something changed.
    async fn store(
        &self,
        id: Uuid,
        revision: i64,
        status: &PullRequestStatus,
        next: DateTime<Utc>,
    ) -> Result<bool, ToolLedgerError>;

    /// Writes only while the row still has `revision`. Returns whether the row was postponed.
    async fn postpone(
        &self,
        id: Uuid,
        revision: i64,
        next: DateTime<Utc>,
    ) -> Result<bool, ToolLedgerError>;
}
