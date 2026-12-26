//! Port of the approval of one production candidate and of the guard that deploys it.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    release::{
        Verdict,
        approval::{ApprovalState, ClaimDenial},
    },
    workflow::operations::OperationState,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::reads::ReadError;

/// The workflow that claims and reports. Taken only from the verified token and its pin.
#[derive(Debug, Clone)]
pub struct DeployCaller {
    pub project: ProjectId,
    pub repository: String,
    pub workflow: String,
    pub git_ref: String,
    pub environment: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ClaimRequest {
    pub approval_id: Uuid,
    pub target: String,
    pub image_digest: String,
    pub source_sha: String,
    pub live_digest: Option<String>,
    pub workflow_run_id: String,
    pub workflow_run_attempt: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Claimed {
    /// The same run and attempt claimed it before.
    #[serde(skip)]
    pub already: bool,
    pub operation_key: String,
    pub action: String,
    pub target: String,
    pub namespace: String,
    pub deployment: String,
    pub image: String,
    pub image_digest: String,
    pub source_sha: String,
    pub target_revision: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ReportRequest {
    pub operation_key: String,
    pub workflow_run_id: String,
    pub workflow_run_attempt: i32,
    pub succeeded: bool,
    pub observed_generation: i64,
    pub observed_digest: Option<String>,
    pub rollout_completed_at: Option<DateTime<Utc>>,
    pub healthy: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportOutcome {
    Confirmed,
    Failed,
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevokeOutcome {
    Revoked,
    Duplicate,
}

#[derive(Debug, Serialize)]
pub struct SubjectView {
    pub target: String,
    pub image_digest: String,
    pub source_sha: String,
    pub verification_revision: String,
}

#[derive(Debug, Serialize)]
pub struct OperationView {
    pub key: String,
    pub state: OperationState,
}

/// The owner's statement that `to_digest` can replace `from_digest`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollbackStatement {
    pub from_digest: String,
    pub to_digest: String,
    pub to_source_sha: String,
    pub migrations_added: i32,
    pub infisical_compatible: bool,
    pub evidence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementOutcome {
    Recorded { id: Uuid },
    Duplicate,
}

#[derive(Debug, thiserror::Error)]
pub enum StatementError {
    #[error("release target not found")]
    TargetNotFound,
    #[error("invalid statement")]
    Invalid,
    #[error("another statement about the same digests is stored")]
    Conflict,
    #[error(transparent)]
    Storage(#[from] ReadError),
}

/// The rollback of the newest observation of a run.
#[derive(Debug, Serialize)]
pub struct RollbackView {
    pub observation_id: Uuid,
    /// `proposed` or `blocked`.
    pub state: String,
    pub blocked_reason: Option<String>,
    pub rollback_run_id: Option<RunId>,
    pub approval_page: Option<String>,
}

/// What the approval page adds for a rollback.
#[derive(Debug, Serialize)]
pub struct RollbackSubject {
    pub from_digest: String,
    pub migrations_added: i32,
    pub infisical_compatible: bool,
}

/// What the approval page shows.
#[derive(Debug, Serialize)]
pub struct ApprovalView {
    pub node_key: String,
    pub state: ApprovalState,
    pub subject: Option<SubjectView>,
    pub verdict: Option<Verdict>,
    pub approval_id: Option<Uuid>,
    pub decided_by: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub operation: Option<OperationView>,
    /// Absent for a deploy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback: Option<RollbackSubject>,
}

#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    #[error("claim denied: {0:?}")]
    Denied(ClaimDenial),
    #[error("the caller is not the pinned deploy workflow")]
    Forbidden,
    #[error("operation not found")]
    OperationNotFound,
    #[error("the report does not match the operation")]
    OperationMismatch,
    #[error(transparent)]
    Storage(#[from] ReadError),
}

#[derive(Debug, thiserror::Error)]
pub enum ApprovalError {
    #[error("run not found")]
    RunNotFound,
    #[error("approval not found")]
    ApprovalNotFound,
    #[error("the approval is consumed")]
    AlreadyConsumed,
    #[error(transparent)]
    Storage(#[from] ReadError),
}

#[async_trait]
pub trait ReleaseApproval: Send + Sync {
    async fn view(
        &self,
        project: ProjectId,
        run: RunId,
        node_key: &str,
    ) -> Result<ApprovalView, ApprovalError>;
    async fn revoke(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        node_key: &str,
        reason: &str,
    ) -> Result<RevokeOutcome, ApprovalError>;
    async fn claim(
        &self,
        caller: &DeployCaller,
        request: ClaimRequest,
    ) -> Result<Claimed, GuardError>;
    async fn report(
        &self,
        caller: &DeployCaller,
        report: ReportRequest,
    ) -> Result<ReportOutcome, GuardError>;
    /// `target` is the text `release_target.target_id`.
    async fn record_statement(
        &self,
        actor: &Actor,
        project: ProjectId,
        target: &str,
        statement: RollbackStatement,
    ) -> Result<StatementOutcome, StatementError>;
    /// The outer `None` means the project has no such run.
    async fn rollback_status(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<Option<RollbackView>>, ReadError>;
}
