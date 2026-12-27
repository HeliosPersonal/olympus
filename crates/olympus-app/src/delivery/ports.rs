//! Ports of the agent delivery.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    agent_contract::{FindingSeverity, ResolvedModel, Responsible, TurnRecord, Usage},
    delivery::{CiConclusion, GateDecision},
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId, TaskId},
    tools::OperationKind,
    workflow::graph::WorkflowGraph,
};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::{
    agent::ports::InstructionSource,
    artifacts::ArtifactView,
    execution::{AdapterError, Claim},
    workflow::repo::RepoReader,
    worktrees::ports::WorktreeGitError,
};

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("unknown project")]
    UnknownProject,
    #[error("invalid repository")]
    InvalidRepository,
    #[error("invalid CI workflow")]
    InvalidWorkflow,
    #[error("the agent image is not pinned by digest")]
    InvalidImage,
    #[error(transparent)]
    Adapter(AdapterError),
}

/// What an operator sets up before a project can use the agent delivery.
#[async_trait]
pub trait DeliveryAdmin: Send + Sync {
    /// Publishes the agent delivery graph as the next revision of the workflow `default`,
    /// unless the newest revision is that graph. Returns the project, the newest revision and
    /// whether this call added it.
    async fn publish_agent_workflow(
        &self,
        actor: &Actor,
        slug: &str,
    ) -> Result<(ProjectId, i32, bool), AdminError>;

    /// Sets the repository of the project, its CI workflow file and the image of its agent
    /// Jobs, replacing earlier ones. Without an image the earlier one is cleared.
    async fn set_repository(
        &self,
        actor: &Actor,
        slug: &str,
        repository: &str,
        ci_workflow: &str,
        agent_image: Option<&str>,
    ) -> Result<ProjectId, AdminError>;

    /// Changes a configured repository's automatic merge policy and records the actor.
    async fn set_automatic_merge(
        &self,
        actor: &Actor,
        project: ProjectId,
        enabled: bool,
    ) -> Result<(), AdminError>;
}

/// What a step of the delivery needs to know about its run.
#[derive(Debug, Clone)]
pub struct RunFacts {
    pub project_slug: String,
    pub task_id: TaskId,
    pub task_key: String,
    pub task_revision: i32,
    pub task_snapshot: Value,
    pub source_revision: String,
    pub created_at: DateTime<Utc>,
    pub max_wall_clock_ms: u64,
    /// How long steps of the run have been parked on quota, not capped.
    pub quota_parked_ms: u64,
    pub graph: WorkflowGraph,
    /// The attempts that the claimed step may use.
    pub step_max_attempts: i32,
    pub repository: Option<ProjectRepository>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRepository {
    pub repository: String,
    pub ci_workflow: String,
}

/// A finding that an agent reported, as it is stored: redacted and storable.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StoredFinding {
    pub kind: String,
    pub severity: FindingSeverity,
    pub summary: String,
    pub responsible: Option<Responsible>,
    pub detail: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQaReview {
    pub verdict_id: Uuid,
    pub approved: bool,
    pub rationale: String,
}

/// Work that an agent found and that is not part of its task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutOfScope {
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CiReceipt {
    pub conclusion: CiConclusion,
    pub head_sha: String,
    pub checks: Value,
}

#[derive(Debug, thiserror::Error)]
pub enum DeliveryLedgerError {
    #[error("the claim is no longer live")]
    LeaseLost,
    #[error("delivery ledger: {0}")]
    Adapter(AdapterError),
}

/// The most artifacts that an attempt may leave.
pub const MAX_ATTEMPT_ARTIFACTS: usize = 64;

/// What the agent steps read and write of a run.
#[async_trait]
pub trait AgentLedger: Send + Sync {
    async fn run_facts(&self, claim: &Claim) -> Result<RunFacts, DeliveryLedgerError>;

    /// Whether the claim names a claimed step with a live lease and a started attempt.
    async fn claim_live(&self, claim: &Claim) -> Result<bool, DeliveryLedgerError>;

    /// Records the blocking finding that says why the step is rejected, once for each attempt
    /// and kind.
    async fn record_blocker(
        &self,
        claim: &Claim,
        kind: &'static str,
        detail: Value,
    ) -> Result<(), DeliveryLedgerError>;

    /// The artifacts that carry the attempt of the claim, at most one more than
    /// [`MAX_ATTEMPT_ARTIFACTS`], so that going over the limit is visible.
    async fn attempt_artifacts(
        &self,
        claim: &Claim,
    ) -> Result<Vec<ArtifactView>, DeliveryLedgerError>;

    /// Stores what the result of the attempt reports, unless it was stored before.
    async fn record_result(
        &self,
        claim: &Claim,
        findings: Vec<StoredFinding>,
        review: Option<NewQaReview>,
        out_of_scope: Vec<OutOfScope>,
    ) -> Result<(), DeliveryLedgerError>;

    /// The findings of the succeeded attempt of the newest succeeded `oracle_review` step.
    async fn oracle_findings(&self, run: RunId) -> Result<Vec<StoredFinding>, DeliveryLedgerError>;

    /// The receipt of the newest succeeded `ci` step.
    async fn ci_receipt(&self, run: RunId) -> Result<Option<CiReceipt>, DeliveryLedgerError>;
}

/// What the stored transcript of a Job says.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptFacts {
    pub turns: Vec<TurnRecord>,
    pub usage: Usage,
    pub resolved_model: ResolvedModel,
    pub malformed_lines: usize,
}

/// The mirror, the scratch directory and the transcript parser behind the agent steps.
#[async_trait]
pub trait RunSources: Send + Sync {
    /// Read-only views of the mirror of a project.
    fn repo(&self, slug: &str) -> (Arc<dyn RepoReader>, Arc<dyn InstructionSource>);

    /// A bundle whose history ends at the commit.
    async fn commit_bundle(
        &self,
        slug: &str,
        commit_sha: &str,
    ) -> Result<Vec<u8>, WorktreeGitError>;

    /// Everything that a push of `head_sha` sends to a remote that has `base_sha`: the paths,
    /// and the commits, trees and blobs, not compressed. `BundleTooLarge` when that is more
    /// than is read.
    async fn pushed_content(
        &self,
        slug: &str,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<u8>, WorktreeGitError>;

    fn scratch_path(&self, name: &str) -> PathBuf;

    async fn read_scratch(&self, path: &Path) -> Result<Vec<u8>, WorktreeGitError>;

    async fn write_scratch(&self, path: &Path, bytes: &[u8]) -> Result<(), WorktreeGitError>;

    async fn remove_scratch(&self, path: &Path);

    fn transcript(
        &self,
        lines: &[String],
        requested_model: &str,
        now: DateTime<Utc>,
    ) -> TranscriptFacts;
}

/// The recorded review of a correction to the checks of QA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QaReview {
    pub id: Uuid,
    pub run_id: RunId,
    pub verdict_id: Uuid,
    pub reviewer_attempt: AttemptId,
    pub approved: bool,
    pub rationale: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewDecision {
    pub verdict_id: Option<Uuid>,
    pub review_id: Option<Uuid>,
    pub decision: GateDecision,
    pub reason: String,
    pub finding_detail: Value,
}

#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    #[error("the attempt is not an Oracle review of the run")]
    NotOracle,
    #[error("the run has no such verdict")]
    UnknownVerdict,
    #[error("the review was not given this verdict")]
    VerdictNotGiven,
    #[error("the rationale needs 10 to 1000 characters")]
    RationaleLength,
    #[error("delivery ledger: {0}")]
    Ledger(AdapterError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStatus {
    /// The state of the tool call.
    pub state: String,
    pub finished_at: Option<DateTime<Utc>>,
}

/// What the gates read and write of a run.
#[async_trait]
pub trait GateLedger: Send + Sync {
    /// Whether an agent of the run asked for a change of scope.
    async fn scope_change_requested(&self, run: RunId) -> Result<bool, DeliveryLedgerError>;

    async fn review(&self, verdict: Uuid) -> Result<Option<QaReview>, DeliveryLedgerError>;

    /// The first review of a verdict stands.
    async fn record_qa_review(
        &self,
        actor: &Actor,
        run: RunId,
        reviewer_attempt: AttemptId,
        review: NewQaReview,
    ) -> Result<QaReview, ReviewError>;

    async fn decision(&self, step: StepId) -> Result<Option<GateDecision>, DeliveryLedgerError>;

    /// Stores the decision of the claimed gate and its finding, unless the step has one, and
    /// returns the stored decision.
    async fn record_decision(
        &self,
        claim: &Claim,
        new: NewDecision,
    ) -> Result<GateDecision, DeliveryLedgerError>;

    /// Every attempt of the run, whose tokens nothing that leaves may hold.
    async fn attempt_ids(&self, run: RunId) -> Result<Vec<AttemptId>, DeliveryLedgerError>;
}

/// What the CI step reads of the tool calls of a run.
#[async_trait]
pub trait CiLedger: Send + Sync {
    async fn call(&self, id: Uuid) -> Result<CallStatus, DeliveryLedgerError>;

    /// The newest succeeded call of the integration role for the head, of one step or of any.
    async fn succeeded_call(
        &self,
        run: RunId,
        step: Option<StepId>,
        operation: OperationKind,
        repository: &str,
        head_sha: &str,
    ) -> Result<Option<CallStatus>, DeliveryLedgerError>;

    /// Whether the integration role of the run has a pull request.
    async fn has_pull_request(&self, run: RunId) -> Result<bool, DeliveryLedgerError>;
}
