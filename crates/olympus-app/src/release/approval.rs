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
use serde::Serialize;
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
}
