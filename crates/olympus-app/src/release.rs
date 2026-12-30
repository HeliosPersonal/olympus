//! Port of the evidence of release candidates.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::{CandidateId, ProjectId, RunId},
    release::{EvidenceKind, EvidenceStatus, Verdict},
};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::reads::ReadError;

pub mod approval;
pub mod dispatch;
pub mod observe;

/// Who produced evidence. Taken only from the verified token.
#[derive(Debug, Clone)]
pub struct ProducerIdentity {
    pub repository: String,
    pub workflow: String,
    pub git_ref: String,
    pub run_id: String,
    pub run_attempt: i32,
}

#[derive(Debug, Clone)]
pub struct NewEvidence {
    pub project: ProjectId,
    pub run: RunId,
    pub target: String,
    pub kind: EvidenceKind,
    pub source_sha: String,
    pub image_digest: String,
    pub producer: ProducerIdentity,
    pub result: Value,
    pub observed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceOutcome {
    Recorded {
        candidate_id: CandidateId,
        qualified: bool,
    },
    Duplicate {
        candidate_id: CandidateId,
    },
}

/// The merged commit of a run and the stored verdict that verified its tree.
#[derive(Debug, Clone)]
pub struct PairEvidence {
    pub project: ProjectId,
    pub run: RunId,
    pub merged_sha: String,
    pub merged_tree_sha: String,
    pub verdict_id: Uuid,
}

#[derive(Debug, Clone, serde::Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewReleaseTarget {
    pub target_id: String,
    pub namespace: String,
    pub deployment: String,
    pub image_repo: String,
    pub public_host: String,
    pub source_repository: String,
    pub source_workflow: String,
    pub deploy_repository: String,
    pub deploy_workflow: String,
    pub base_digest: Option<String>,
}

/// What currently depends on the values of a release target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetUse {
    /// A consumed approval whose rollout is not reported.
    DeployInFlight,
    /// An approval that can still be claimed.
    ApprovalOpen,
    /// A live run with a candidate or a prepared rollback that is not yet deployed.
    ReleasePending,
}

/// The redacted projection of a candidate. Holds no token, claim, producer repository, workflow,
/// ref or raw result.
#[derive(Debug, Serialize)]
pub struct CandidateView {
    pub id: CandidateId,
    pub run_id: RunId,
    pub target: String,
    pub source_sha: String,
    pub image_digest: String,
    pub target_revision: Option<String>,
    pub state: String,
    pub verification_revision: Option<String>,
    pub verdict: Verdict,
    pub implementation_commit_sha: Option<String>,
    pub qa_commit_sha: Option<String>,
    pub smoke: Option<SmokeView>,
    pub tests: Option<TestsView>,
    pub evidence: Vec<EvidenceView>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct SmokeView {
    /// The digest the smoke check ran.
    pub image_digest: String,
    pub result: String,
    pub fixture_id: String,
    pub health_status: u64,
    pub cleanup: String,
    pub started_at: String,
    pub finished_at: String,
}

#[derive(Debug, Serialize)]
pub struct TestsView {
    pub passed: u64,
    pub failed: u64,
    pub skipped: u64,
    pub status: EvidenceStatus,
}

#[derive(Debug, Serialize)]
pub struct EvidenceView {
    pub kind: EvidenceKind,
    pub status: EvidenceStatus,
    pub producer_run_id: String,
    pub producer_run_attempt: i32,
    pub observed_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum EvidenceError {
    #[error("unknown project")]
    UnknownProject,
    #[error("unknown run")]
    UnknownRun,
    #[error("unknown release target")]
    UnknownTarget,
    #[error("the producer is not trusted by the release target")]
    ProducerNotTrusted,
    #[error("the caller may not do this")]
    Forbidden,
    #[error("simulated or estimated evidence")]
    Simulated,
    #[error("invalid evidence")]
    InvalidResult,
    #[error("invalid release target")]
    InvalidTarget,
    #[error("the base digest of a registered target cannot be changed")]
    BaseDigestFixed,
    #[error("the release target is in use: {0:?}")]
    TargetInUse(TargetUse),
    #[error("no release candidate for the evidence")]
    CandidateNotFound,
    #[error("the source commit does not match the candidate")]
    SourceMismatch,
    #[error("no passed verdict of this run")]
    VerdictNotPassed,
    #[error("the merged tree is not the verified tree")]
    TreeMismatch,
    #[error("the evidence conflicts with what is stored")]
    Conflict,
    #[error(transparent)]
    Storage(#[from] ReadError),
}

#[async_trait]
pub trait ReleaseEvidence: Send + Sync {
    async fn record_evidence(
        &self,
        evidence: NewEvidence,
    ) -> Result<EvidenceOutcome, EvidenceError>;
    /// Records the Developer and QA pair from a stored verdict.
    async fn record_pair_evidence(
        &self,
        actor: &Actor,
        pair: PairEvidence,
    ) -> Result<EvidenceOutcome, EvidenceError>;
    /// Returns the project and whether the target was created.
    async fn register_release_target(
        &self,
        actor: &Actor,
        slug: &str,
        target: NewReleaseTarget,
    ) -> Result<(ProjectId, bool), EvidenceError>;
    /// The registered targets of the project, by name.
    async fn release_targets(
        &self,
        project: ProjectId,
    ) -> Result<Vec<NewReleaseTarget>, EvidenceError>;
    /// Creates the target or updates its values. The base digest is set only at creation: an
    /// omitted one keeps the stored one. Values that a release depends on are not changed
    /// ([`EvidenceError::TargetInUse`]). Returns the stored target and whether it was created.
    async fn save_release_target(
        &self,
        actor: &Actor,
        project: ProjectId,
        target: NewReleaseTarget,
    ) -> Result<(NewReleaseTarget, bool), EvidenceError>;
    /// The newest candidate of the run.
    async fn run_candidate(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<CandidateView>, EvidenceError>;
    /// Newest first.
    async fn candidates(
        &self,
        project: ProjectId,
        target: Option<&str>,
        limit: u32,
    ) -> Result<Vec<CandidateView>, EvidenceError>;
}
