//! Ports of the composition of two commits, the check runner and the verdicts.

use std::path::PathBuf;

use async_trait::async_trait;
use olympus_domain::{
    domain::actor::Actor,
    evidence::{CheckReport, TreeEntry, VerdictRow},
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, TaskId},
};
use uuid::Uuid;

use crate::{
    execution::{AdapterError, Claim},
    worktrees::ports::WorktreeGitError,
};

/// The tree of two merged commits, or the paths that conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Merge {
    Clean {
        tree_sha: String,
    },
    /// Sorted and unique.
    Conflicts(Vec<String>),
}

/// Composes commits in the bare mirror. Runs nothing of the repository.
#[async_trait]
pub trait CompositionRepository: Send + Sync {
    /// Merges the two commits against `base_sha`, never against a base found in the history.
    async fn merge_tree(
        &self,
        slug: &str,
        base_sha: &str,
        developer_sha: &str,
        qa_sha: &str,
    ) -> Result<Merge, WorktreeGitError>;

    /// Equal arguments give an equal commit.
    async fn commit_tree(
        &self,
        slug: &str,
        tree_sha: &str,
        parents: &[String],
        message: &str,
    ) -> Result<String, WorktreeGitError>;

    /// Only a reference under `refs/olympus/verify/` can be written.
    async fn pin(
        &self,
        slug: &str,
        reference: &str,
        commit_sha: &str,
    ) -> Result<(), WorktreeGitError>;

    /// The commit and the tree of a reference.
    async fn resolve(
        &self,
        slug: &str,
        reference: &str,
    ) -> Result<Option<(String, String)>, WorktreeGitError>;

    /// The entries under the prefixes, none without a prefix. `commit_sha` may name a tree.
    async fn entries(
        &self,
        slug: &str,
        commit_sha: &str,
        prefixes: &[String],
    ) -> Result<Vec<TreeEntry>, WorktreeGitError>;
}

/// What to check and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRequest {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
    pub slug: String,
    pub mirror_dir: PathBuf,
    pub commit_sha: String,
    pub tree_sha: String,
    pub commands: Vec<String>,
    /// The claim of the verification step.
    pub claim: Claim,
    /// The paths that hold the acceptance tests of QA.
    pub qa_paths: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum CheckRunnerError {
    #[error("the check runner is unavailable: {0}")]
    Unavailable(AdapterError),
    #[error("the checks did not finish in time")]
    TimedOut,
    #[error("the commit is too large for a bundle")]
    BundleTooLarge,
}

/// Runs the check commands on a commit, away from the Olympus host.
#[async_trait]
pub trait CheckRunner: Send + Sync {
    async fn run(&self, request: &CheckRequest) -> Result<CheckReport, CheckRunnerError>;
}

/// The highest revision of the brief and what each role pinned last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentBrief {
    pub id: Uuid,
    pub revision: i32,
    pub pack_artifact_id: ArtifactId,
    pub pack_sha256: [u8; 32],
    /// The brief of the newest pin of the role.
    pub developer_pin: Option<Uuid>,
    pub qa_pin: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationInputs {
    pub project_slug: String,
    pub task_id: TaskId,
    pub task_key: String,
    pub source_revision: String,
    pub brief: Option<CurrentBrief>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVerdict {
    /// The ledger gives the id.
    pub row: VerdictRow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inserted {
    New(VerdictRow),
    /// A `pass` or `fail` verdict of the same brief and heads was stored before.
    Existing(VerdictRow),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFinding {
    pub kind: &'static str,
    pub detail: serde_json::Value,
}

#[derive(Debug, thiserror::Error)]
pub enum VerificationLedgerError {
    #[error("the claim is no longer live")]
    LeaseLost,
    #[error("the brief is at revision {current_revision}")]
    StaleCriteria { current_revision: i32 },
    #[error("another verdict of the run was stored first")]
    Raced,
    #[error("verification ledger: {0}")]
    Adapter(AdapterError),
}

/// The verdicts of a run and the findings of a blocked verification.
#[async_trait]
pub trait VerificationLedger: Send + Sync {
    async fn inputs(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<VerificationInputs>, VerificationLedgerError>;

    /// The `pass` or `fail` verdict, else the newest `environment` one.
    async fn for_inputs(
        &self,
        run: RunId,
        brief: Uuid,
        developer_sha: &str,
        qa_sha: &str,
    ) -> Result<Option<VerdictRow>, VerificationLedgerError>;

    /// Newest first.
    async fn by_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<VerdictRow>, VerificationLedgerError>;

    async fn get(
        &self,
        project: ProjectId,
        id: Uuid,
    ) -> Result<Option<VerdictRow>, VerificationLedgerError>;

    /// Writes only for a live claim, the current brief and the newest composed commit.
    async fn insert(
        &self,
        actor: &Actor,
        claim: &Claim,
        new: NewVerdict,
    ) -> Result<Inserted, VerificationLedgerError>;

    /// At most one finding of a kind for each attempt.
    async fn record_finding(
        &self,
        claim: &Claim,
        finding: NewFinding,
    ) -> Result<(), VerificationLedgerError>;

    /// The heads of the integration pushes of the run that have not ended.
    async fn open_integration_push(
        &self,
        run: RunId,
    ) -> Result<Vec<String>, VerificationLedgerError>;
}
