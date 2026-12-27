//! One worktree and one owned branch for the Developer and the QA role of a run.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    workflow::{
        role_branch::{branch_name, worktree_dir_name},
        roles::Role,
        scope::{ChangedPath, ScopeRules, ScopeViolation},
    },
};
use uuid::Uuid;

use super::ports::{
    BranchLedgerError, Checkout, DirState, NewRoleBranch, RoleBranchRow, RoleBranches,
    RunWorkspaceFacts, WorktreeGitError, WorktreeRepository,
};

mod head;

pub use head::HeadLimits;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleWorktreeSpec {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub role: Role,
    pub base_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleWorktree {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub path: PathBuf,
    pub branch: String,
    pub role: Role,
    pub base_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadRecord {
    pub role_branch_id: Uuid,
    pub head_sha: String,
    pub files_changed: i32,
    /// False when the head was already stored.
    pub recorded: bool,
}

/// A head that came in through a bundle and is now checked out and recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedHead {
    pub head_sha: String,
    pub changed: Vec<ChangedPath>,
    pub mirror_dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum WorktreeError {
    #[error("the role {} has no worktree", .0.as_str())]
    RoleWithoutWorktree(Role),
    #[error("the run does not exist")]
    RunNotFound,
    #[error("the task key cannot name a branch")]
    InvalidTaskKey,
    #[error("the mirror does not have the commit {0}")]
    UnknownBase(String),
    #[error("the run is pinned to {run}, not {requested}")]
    WrongBase { run: String, requested: String },
    #[error("the role branch is pinned to {pinned}, not {requested}")]
    BaseConflict { pinned: String, requested: String },
    #[error("another run owns the branch {0}")]
    BranchTaken(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("changes outside the role scope: {0:?}")]
    Scope(Vec<ScopeViolation>),
    #[error("the head does not descend from the recorded head")]
    NotDescendant,
    #[error("{0} changed paths, above the limit")]
    TooManyChanges(usize),
    #[error("the head tree has more than {0} entries")]
    TooManyTreeEntries(usize),
    #[error("the added and changed files are larger than {0} bytes")]
    InflatedTooLarge(u64),
    #[error("the role has no commits")]
    NoCommits,
    #[error(transparent)]
    Git(#[from] WorktreeGitError),
    #[error(transparent)]
    Ledger(#[from] BranchLedgerError),
}

pub struct RoleWorktrees {
    roles: Arc<dyn RoleBranches>,
    git: Arc<dyn WorktreeRepository>,
    limits: HeadLimits,
}

/// The stored branch of a role whose worktree has it checked out.
struct OwnedCheckout {
    slug: String,
    dir: String,
    row: RoleBranchRow,
    head_sha: String,
}

impl RoleWorktrees {
    pub fn new(roles: Arc<dyn RoleBranches>, git: Arc<dyn WorktreeRepository>) -> Self {
        Self {
            roles,
            git,
            limits: HeadLimits::default(),
        }
    }

    /// Replaces the limits on the head of a role.
    pub fn with_head_limits(mut self, limits: HeadLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Returns the worktree of a role, pinned to the base revision of the run. Never falls back
    /// to another base or takes over a branch.
    pub async fn create(
        &self,
        actor: &Actor,
        spec: &RoleWorktreeSpec,
    ) -> Result<RoleWorktree, WorktreeError> {
        let dir = dir_name(spec.run_id, spec.role)?;
        let facts = self.facts(spec.project_id, spec.run_id).await?;
        let row = self
            .roles
            .find(spec.project_id, spec.run_id, spec.role)
            .await?;
        self.check_base(actor, spec, &facts, row.as_ref()).await?;

        let slug = &facts.project_slug;
        let branch = match &row {
            Some(row) => row.branch.clone(),
            None => branch_name(&facts.task_key, spec.run_id, spec.role)
                .ok_or(WorktreeError::InvalidTaskKey)?,
        };
        let owner = self.roles.branch_run(spec.project_id, &branch).await?;
        if owner.is_some_and(|run| run != spec.run_id) {
            return Err(WorktreeError::BranchTaken(branch));
        }

        let expected = row
            .as_ref()
            .map_or(&spec.base_revision, |row| &row.head_sha);
        let worktree = |path| RoleWorktree {
            project_id: spec.project_id,
            run_id: spec.run_id,
            path,
            branch: branch.clone(),
            role: spec.role,
            base_sha: spec.base_revision.clone(),
        };
        let adopted = match self.git.inspect(slug, &dir).await? {
            DirState::Foreign => return Err(conflict("the directory is not this worktree")),
            DirState::Worktree(checkout) => {
                if checkout.branch.as_ref() != Some(&branch) {
                    return Err(conflict("the worktree does not belong to the role branch"));
                }
                if row.is_some() {
                    self.require_descendant(slug, expected, &checkout.head_sha)
                        .await?;
                    return Ok(worktree(self.git.path(&dir).await?));
                }
                // A creation that stopped before the insert left it.
                if checkout.head_sha != spec.base_revision {
                    return Err(conflict("an unrecorded worktree is not at the base"));
                }
                Some(self.git.path(&dir).await?)
            }
            DirState::Absent => None,
        };
        let created = adopted.is_none();

        let path = match adopted {
            Some(path) => path,
            None => match self.git.branch_head(slug, &branch).await? {
                Some(head) => {
                    if row.is_some() {
                        self.require_descendant(slug, expected, &head).await?;
                    } else if head != spec.base_revision {
                        return Err(conflict("an unrecorded branch is not at the base"));
                    }
                    self.git.add(slug, &dir, &branch, None).await?
                }
                None => {
                    // Creating the branch again at the base would drop the recorded head.
                    if *expected != spec.base_revision {
                        return Err(conflict("the branch with recorded work is gone"));
                    }
                    self.git
                        .add(slug, &dir, &branch, Some(&spec.base_revision))
                        .await?
                }
            },
        };

        if row.is_none() {
            let new = NewRoleBranch {
                project_id: spec.project_id,
                run_id: spec.run_id,
                role: spec.role,
                branch: branch.clone(),
                base_sha: spec.base_revision.clone(),
            };
            if let Err(error) = self.roles.insert(actor, new).await {
                // The insert error is the one to report; a leftover directory without a row
                // is completed or refused by the next `create`.
                if created {
                    let _ = self.git.remove(Some(slug), &dir).await;
                }
                return Err(match error {
                    BranchLedgerError::BranchTaken => WorktreeError::BranchTaken(branch),
                    error => error.into(),
                });
            }
        }
        Ok(worktree(path))
    }

    /// Records the head of the worktree after checking it against the role scope.
    pub async fn record_head(
        &self,
        actor: &Actor,
        wt: &RoleWorktree,
        rules: &ScopeRules,
    ) -> Result<HeadRecord, WorktreeError> {
        let owned = self.owned(wt).await?;
        let changed = self
            .check_head(&owned.slug, &owned.row, &owned.head_sha, rules)
            .await?;
        self.store_head(actor, &owned.row, owned.head_sha, changed.len())
            .await
    }

    /// Bundles the role branch at its current commit for an agent Job.
    pub async fn create_bundle(&self, wt: &RoleWorktree, out: &Path) -> Result<u64, WorktreeError> {
        let owned = self.owned(wt).await?;
        Ok(self
            .git
            .create_bundle(&owned.slug, &owned.dir, &owned.row.branch, out)
            .await?)
    }

    /// Moves the role branch to the head of a bundle from an agent Job. A bundle that fails a
    /// check moves no branch and records nothing.
    pub async fn import_bundle(
        &self,
        actor: &Actor,
        wt: &RoleWorktree,
        bundle: &Path,
        rules: &ScopeRules,
    ) -> Result<ImportedHead, WorktreeError> {
        let owned = self.owned(wt).await?;
        let head_sha = self
            .git
            .read_bundle(&owned.slug, &owned.dir, bundle)
            .await?;
        let checked = self
            .check_head(&owned.slug, &owned.row, &head_sha, rules)
            .await;
        let changed = self.settle(&owned, checked).await?;
        self.git
            .fast_forward(&owned.slug, &owned.dir, &head_sha)
            .await?;
        self.store_head(actor, &owned.row, head_sha.clone(), changed.len())
            .await?;
        Ok(ImportedHead {
            head_sha,
            changed,
            mirror_dir: self.git.mirror_dir(&owned.slug),
        })
    }

    /// Keeps the objects of a bundle that passed and removes those of a refused one. It runs
    /// before the branch moves, so that no branch points into a pack that can still be removed.
    async fn settle(
        &self,
        owned: &OwnedCheckout,
        checked: Result<Vec<ChangedPath>, WorktreeError>,
    ) -> Result<Vec<ChangedPath>, WorktreeError> {
        let accepted = match &checked {
            Ok(_) | Err(WorktreeError::NoCommits) => true,
            Err(
                WorktreeError::NotDescendant
                | WorktreeError::Scope(_)
                | WorktreeError::TooManyChanges(_)
                | WorktreeError::TooManyTreeEntries(_)
                | WorktreeError::InflatedTooLarge(_),
            ) => false,
            // The next read for the directory removes what stays marked.
            Err(_) => return checked,
        };
        let settled = self
            .git
            .settle_bundle(&owned.slug, &owned.dir, accepted)
            .await;
        match (settled, checked) {
            // A head whose pack is still marked must not be checked out.
            (Err(cause), Ok(_)) => Err(cause.into()),
            (Err(cause), refused) => {
                tracing::warn!(%cause, "a bundle was not settled");
                refused
            }
            (Ok(()), checked) => checked,
        }
    }

    /// Removes the worktree directory. The branch stays in the mirror as evidence.
    pub async fn remove(&self, wt: &RoleWorktree) -> Result<(), WorktreeError> {
        let dir = dir_name(wt.run_id, wt.role)?;
        let slug = self.roles.project_slug(wt.project_id).await?;
        self.git.remove(slug.as_deref(), &dir).await?;
        Ok(())
    }

    /// Removes both worktrees of a run and returns how many directories were removed.
    pub async fn reap_run(&self, run: RunId) -> Result<usize, WorktreeError> {
        let rows = self.roles.for_run(run).await?;
        let slug = rows.first().map(|(slug, _)| slug.as_str());
        let mut removed = 0;
        for role in [Role::Developer, Role::Qa] {
            let dir = dir_name(run, role)?;
            removed += usize::from(self.git.remove(slug, &dir).await?);
        }
        Ok(removed)
    }

    async fn facts(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<RunWorkspaceFacts, WorktreeError> {
        self.roles
            .run_facts(project, run)
            .await?
            .ok_or(WorktreeError::RunNotFound)
    }

    async fn check_base(
        &self,
        actor: &Actor,
        spec: &RoleWorktreeSpec,
        facts: &RunWorkspaceFacts,
        row: Option<&RoleBranchRow>,
    ) -> Result<(), WorktreeError> {
        let requested = &spec.base_revision;
        if let Some(row) = row.filter(|row| row.base_sha != *requested) {
            self.roles
                .record_conflict(
                    actor,
                    spec.project_id,
                    spec.run_id,
                    spec.role,
                    &row.base_sha,
                    requested,
                )
                .await?;
            return Err(WorktreeError::BaseConflict {
                pinned: row.base_sha.clone(),
                requested: requested.clone(),
            });
        }
        if facts.source_revision != *requested {
            return Err(WorktreeError::WrongBase {
                run: facts.source_revision.clone(),
                requested: requested.clone(),
            });
        }
        if !self.git.has_commit(&facts.project_slug, requested).await? {
            return Err(WorktreeError::UnknownBase(requested.clone()));
        }
        Ok(())
    }

    async fn require_descendant(
        &self,
        slug: &str,
        expected: &str,
        head: &str,
    ) -> Result<(), WorktreeError> {
        if self.git.is_ancestor(slug, expected, head).await? {
            Ok(())
        } else {
            Err(conflict("the head does not descend from the recorded head"))
        }
    }

    /// Fails unless the worktree has the stored role branch checked out.
    async fn owned(&self, wt: &RoleWorktree) -> Result<OwnedCheckout, WorktreeError> {
        let dir = dir_name(wt.run_id, wt.role)?;
        let facts = self.facts(wt.project_id, wt.run_id).await?;
        let row = self
            .roles
            .find(wt.project_id, wt.run_id, wt.role)
            .await?
            .ok_or_else(|| conflict("the role has no branch"))?;
        match self.git.inspect(&facts.project_slug, &dir).await? {
            DirState::Worktree(Checkout { head_sha, branch })
                if branch.as_ref() == Some(&row.branch) =>
            {
                Ok(OwnedCheckout {
                    slug: facts.project_slug,
                    dir,
                    row,
                    head_sha,
                })
            }
            _ => Err(conflict("the worktree does not have the role branch")),
        }
    }
}

fn dir_name(run: RunId, role: Role) -> Result<String, WorktreeError> {
    worktree_dir_name(run, role).ok_or(WorktreeError::RoleWithoutWorktree(role))
}

fn conflict(reason: &str) -> WorktreeError {
    WorktreeError::Conflict(reason.to_owned())
}
