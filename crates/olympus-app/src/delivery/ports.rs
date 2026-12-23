//! Ports of the agent delivery.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    agent_contract::{FindingSeverity, ResolvedModel, Responsible, TurnRecord, Usage},
    delivery::CiConclusion,
    domain::actor::Actor,
    ids::{ProjectId, RunId, TaskId},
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

    /// Sets the repository of the project and its CI workflow file, replacing earlier ones.
    async fn set_repository(
        &self,
        actor: &Actor,
        slug: &str,
        repository: &str,
        ci_workflow: &str,
    ) -> Result<ProjectId, AdminError>;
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

    /// The artifacts that carry the attempt of the claim.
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
