//! Storage and `git` ports of the role worktrees.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    workflow::{roles::Role, scope::ChangedPath},
};
use uuid::Uuid;

use crate::execution::AdapterError;

/// What the database says about a run that needs a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunWorkspaceFacts {
    pub project_slug: String,
    pub task_key: String,
    pub source_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleBranchRow {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub role: Role,
    pub branch: String,
    pub base_sha: String,
    /// The current head: the last recorded one, else the base.
    pub head_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRoleBranch {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub role: Role,
    pub branch: String,
    pub base_sha: String,
}

#[derive(Debug, thiserror::Error)]
pub enum BranchLedgerError {
    #[error("the branch name is taken")]
    BranchTaken,
    #[error("the recorded head is no longer the checked one")]
    HeadMoved,
    #[error(transparent)]
    Adapter(AdapterError),
}

/// Append-only record of the branch and the heads that each role of a run owns.
#[async_trait]
pub trait RoleBranches: Send + Sync {
    async fn project_slug(&self, project: ProjectId) -> Result<Option<String>, BranchLedgerError>;

    /// The repository currently configured for the project, if any.
    async fn project_repository(
        &self,
        _project: ProjectId,
    ) -> Result<Option<String>, BranchLedgerError> {
        Ok(None)
    }

    /// The run that owns the branch name.
    async fn branch_run(
        &self,
        project: ProjectId,
        branch: &str,
    ) -> Result<Option<RunId>, BranchLedgerError>;

    async fn run_facts(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunWorkspaceFacts>, BranchLedgerError>;

    async fn find(
        &self,
        project: ProjectId,
        run: RunId,
        role: Role,
    ) -> Result<Option<RoleBranchRow>, BranchLedgerError>;

    /// The rows of a run, each with the project slug.
    async fn for_run(&self, run: RunId) -> Result<Vec<(String, RoleBranchRow)>, BranchLedgerError>;

    /// Returns the stored row when the run already has one for the role.
    async fn insert(
        &self,
        actor: &Actor,
        new: NewRoleBranch,
    ) -> Result<RoleBranchRow, BranchLedgerError>;

    async fn record_conflict(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        role: Role,
        pinned: &str,
        requested: &str,
    ) -> Result<(), BranchLedgerError>;

    /// Inserts only while the current head is still `branch.head_sha`, else `HeadMoved`.
    /// Returns whether a row was inserted.
    async fn record_head(
        &self,
        actor: &Actor,
        branch: &RoleBranchRow,
        head_sha: &str,
        files_changed: i32,
    ) -> Result<bool, BranchLedgerError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub head_sha: String,
    /// `None` when the head is detached.
    pub branch: Option<String>,
}

/// What the tree of a head holds, compared with the tree of its base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeScan {
    /// Entries of the head tree. Counting stops above the limit, and the other fields are
    /// then empty.
    pub entries: usize,
    /// The inflated size of the blobs that the head adds or changes.
    pub inflated_bytes: u64,
    /// The symlinks and submodules that the head adds or changes.
    pub changed_links: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirState {
    Absent,
    Worktree(Checkout),
    /// A symlink, or anything that is not a worktree of this mirror.
    Foreign,
}

#[derive(Debug, thiserror::Error)]
pub enum WorktreeGitError {
    #[error("the path {0:?} leaves the worktree root")]
    PathEscape(String),
    #[error("the bundle has {0} bytes, above the limit")]
    BundleTooLarge(u64),
    #[error("bad bundle: {0}")]
    BadBundle(String),
    #[error("git failed: {0}")]
    Git(String),
    #[error("git did not finish in time")]
    Timeout,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// The mirrors and the worktrees on the Olympus volume.
#[async_trait]
pub trait WorktreeRepository: Send + Sync {
    /// A mirror that is not bare is a `Git` error.
    async fn has_commit(&self, slug: &str, sha: &str) -> Result<bool, WorktreeGitError>;

    async fn branch_head(
        &self,
        slug: &str,
        branch: &str,
    ) -> Result<Option<String>, WorktreeGitError>;

    async fn inspect(&self, slug: &str, dir: &str) -> Result<DirState, WorktreeGitError>;

    /// With a `base`, creates the branch there first.
    async fn add(
        &self,
        slug: &str,
        dir: &str,
        branch: &str,
        base: Option<&str>,
    ) -> Result<PathBuf, WorktreeGitError>;

    async fn path(&self, dir: &str) -> Result<PathBuf, WorktreeGitError>;

    async fn is_ancestor(
        &self,
        slug: &str,
        ancestor: &str,
        head: &str,
    ) -> Result<bool, WorktreeGitError>;

    /// Reads the head tree without holding more of it than `max_entries`. Call it before
    /// `changes`, which `git` computes as a whole.
    async fn scan_tree(
        &self,
        slug: &str,
        base: &str,
        head: &str,
        max_entries: usize,
    ) -> Result<TreeScan, WorktreeGitError>;

    async fn changes(
        &self,
        slug: &str,
        base: &str,
        head: &str,
    ) -> Result<Vec<ChangedPath>, WorktreeGitError>;

    /// Writes `HEAD` and the role branch of the worktree to `out` and returns its size.
    async fn create_bundle(
        &self,
        slug: &str,
        dir: &str,
        branch: &str,
        out: &Path,
    ) -> Result<u64, WorktreeGitError>;

    /// Adds the objects of a bundle and returns its `HEAD`. Moves no ref.
    async fn read_bundle(
        &self,
        slug: &str,
        dir: &str,
        bundle: &Path,
    ) -> Result<String, WorktreeGitError>;

    /// Keeps or removes the packs that `read_bundle` marked for `dir`.
    async fn settle_bundle(
        &self,
        slug: &str,
        dir: &str,
        accepted: bool,
    ) -> Result<(), WorktreeGitError>;

    async fn fast_forward(&self, slug: &str, dir: &str, sha: &str) -> Result<(), WorktreeGitError>;

    /// The runs that have a role worktree directory, sorted.
    async fn run_ids(&self) -> Result<Vec<RunId>, WorktreeGitError>;

    /// Returns whether something was removed.
    async fn remove(&self, slug: Option<&str>, dir: &str) -> Result<bool, WorktreeGitError>;

    fn mirror_dir(&self, slug: &str) -> PathBuf;
}
