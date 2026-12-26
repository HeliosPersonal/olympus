//! Ports of agent Jobs: the ledger of grants, accounts and Jobs, and the cluster that runs them.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_jobs::{AttemptOutcome, JobDenied, JobIds, JobObservation},
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
    storage::claims::ClaimRef,
    workflow::roles::Role,
};
use uuid::Uuid;

use crate::execution::{AdapterError, Claim};

/// A claimed attempt that wants a Job.
pub struct JobRequest<'a> {
    pub claim: &'a Claim,
    pub grant_id: Uuid,
    pub envelope: &'a TaskEnvelope,
}

pub fn job_ids(claim: &Claim) -> JobIds {
    JobIds {
        project_id: claim.project_id,
        run_id: claim.run_id,
        step_id: claim.step_id,
        attempt_id: claim.attempt_id,
        node_key: claim.node_key.clone(),
        iteration: claim.iteration,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Reserved,
    /// A create was sent and may have succeeded.
    Uncertain,
    Submitted,
    Finished,
}

impl JobState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Uncertain => "uncertain",
            Self::Submitted => "submitted",
            Self::Finished => "finished",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRow {
    pub attempt_id: AttemptId,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub job_name: String,
    pub operation_key: String,
    /// The name of the account's Secret, never its content. A check Job has no account.
    pub secret_ref: Option<String>,
    /// The agent image of the project when the row was written.
    pub image: Option<String>,
    pub egress_revision: i32,
    pub state: JobState,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug)]
pub enum Reservation {
    /// The attempt holds an account and may create its Job.
    Held(JobRow),
    /// The unfinished Job of an earlier attempt, which must go first.
    Previous(JobRow),
    NoCapacity,
    /// Every account that could run it waits for its quota, the first until this time.
    QuotaParked(DateTime<Utc>),
    AccountExpired,
    Denied(JobDenied),
    LeaseLost,
}

/// Why a step waits without using up an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferReason {
    AccountAtCapacity,
    ClusterQuota,
    CiPending,
    OwnerMergePending,
    MergePending,
    CandidatePending,
}

impl DeferReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AccountAtCapacity => "account_at_capacity",
            Self::ClusterQuota => "cluster_quota",
            Self::CiPending => "ci_pending",
            Self::OwnerMergePending => "owner_merge_pending",
            Self::MergePending => "merge_pending",
            Self::CandidatePending => "candidate_pending",
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("agent Job ledger: {0}")]
pub struct JobLedgerError(pub AdapterError);

/// The durable record of Jobs. An unfinished row holds its provider account.
#[async_trait]
pub trait JobLedger: Send + Sync {
    async fn reserve(
        &self,
        actor: &Actor,
        request: &JobRequest<'_>,
        namespace: &str,
    ) -> Result<Reservation, JobLedgerError>;

    /// Reserves the check Job of the attempt, which holds no account. `input` is what the Job
    /// may download. Returns `Held`, `Previous`, `Denied` or `LeaseLost`.
    async fn reserve_checks(
        &self,
        actor: &Actor,
        claim: &Claim,
        namespace: &str,
        input: ArtifactId,
    ) -> Result<Reservation, JobLedgerError>;

    /// Records `Uncertain` or `Submitted` on an unfinished row. `false` when no open row was
    /// changed.
    async fn set_state(&self, attempt: AttemptId, state: JobState) -> Result<bool, JobLedgerError>;

    /// Whether the claim is still current, its lease live and its Job unfinished.
    async fn holds(&self, claim: &ClaimRef) -> Result<bool, JobLedgerError>;

    /// Closes the row and frees its account. A finished row keeps its outcome.
    async fn finish(
        &self,
        actor: &Actor,
        attempt: AttemptId,
        outcome: &AttemptOutcome,
    ) -> Result<(), JobLedgerError>;

    /// Puts the step back for a minute without using up an attempt. Returns whether it did.
    async fn defer(
        &self,
        actor: &Actor,
        claim: &Claim,
        reason: DeferReason,
    ) -> Result<bool, JobLedgerError>;

    /// The newest grant that is neither revoked nor expired.
    async fn current_grant(&self, project: ProjectId) -> Result<Option<Uuid>, JobLedgerError>;

    /// The unfinished rows whose attempt has ended, oldest first.
    async fn abandoned(&self) -> Result<Vec<JobRow>, JobLedgerError>;

    /// The names that no attempt needs, in input order: without a row, or with a row that was
    /// closed because the Job was gone. A create that timed out may be stored after that.
    async fn unknown_jobs(&self, names: &[String]) -> Result<Vec<String>, JobLedgerError>;

    /// The runs that do not exist or finished at `before` or earlier.
    async fn ended_runs(
        &self,
        runs: &[RunId],
        before: DateTime<Utc>,
    ) -> Result<Vec<RunId>, JobLedgerError>;
}

#[async_trait]
pub trait JobInputs: Send + Sync {
    /// Whether the Job of the attempt was reserved with the artifact as an input.
    async fn declared(
        &self,
        attempt: AttemptId,
        artifact: ArtifactId,
    ) -> Result<bool, JobLedgerError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewGrant {
    pub project_id: ProjectId,
    pub namespace: String,
    pub roles: Vec<Role>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum JobAdminError {
    /// `namespace`, `roles`, `expires_at` or `hosts`.
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("agent Job administration: {0}")]
    Adapter(AdapterError),
}

/// What the owner decides about agent Jobs.
#[async_trait]
pub trait JobAdmin: Send + Sync {
    async fn issue_grant(&self, actor: &Actor, new: NewGrant) -> Result<Uuid, JobAdminError>;

    /// Returns whether the grant was active.
    async fn revoke_grant(
        &self,
        actor: &Actor,
        project: ProjectId,
        grant: Uuid,
    ) -> Result<bool, JobAdminError>;

    /// Returns the new revision.
    async fn publish_allowlist(
        &self,
        actor: &Actor,
        project: ProjectId,
        role: Role,
        hosts: Vec<String>,
    ) -> Result<i32, JobAdminError>;
}

/// Everything a Job is made of. Has no `Debug`, because it holds the attempt token.
pub struct JobSpec {
    pub attempt_id: AttemptId,
    pub project_id: ProjectId,
    pub run_id: RunId,
    /// `None` is a check Job.
    pub role: Option<Role>,
    pub operation_key: String,
    pub secret_ref: Option<String>,
    /// `None` is the configured image of agent Jobs.
    pub image: Option<String>,
    pub egress_revision: i32,
    pub active_deadline_seconds: i64,
    pub envelope: Vec<u8>,
    pub token: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ClusterError {
    #[error("the namespace quota is used up")]
    Quota,
    /// `reason` is the machine-readable reason only: a message may repeat what was sent.
    #[error("the cluster refused the request: {status} {reason}")]
    Rejected { status: u16, reason: String },
    /// The request may have been carried out.
    #[error("the cluster is unavailable: {0}")]
    Unavailable(AdapterError),
}

/// The namespace that runs the Jobs.
#[async_trait]
pub trait JobCluster: Send + Sync {
    fn namespace(&self) -> &str;

    /// Creates the Job and the Secret of the attempt. Reads the Job by name first, so that
    /// repeating the call never makes a second Job.
    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError>;

    async fn observe(&self, job_name: &str) -> Result<Option<JobObservation>, ClusterError>;

    /// Asks for the removal of a Job and its pods. An absent Job is fine.
    async fn delete(&self, job_name: &str) -> Result<(), ClusterError>;

    /// The Jobs that Olympus manages.
    async fn job_names(&self) -> Result<Vec<String>, ClusterError>;
}
