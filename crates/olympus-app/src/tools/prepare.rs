//! The checks of an accepted call that need the recorded heads and the changed paths. No
//! provider call.

use std::path::PathBuf;

use olympus_domain::{
    tools::{Operation, OperationRole, ProtectedPaths, ToolDenied, workflow_changes},
    workflow::{roles::Role, scope::ChangedPath},
};

use super::{
    execute::ToolExecutor,
    ports::{ToolCall, ToolLedgerError},
};
use crate::worktrees::ports::{BranchLedgerError, WorktreeGitError};

/// What the write needs beside the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub mirror_dir: PathBuf,
    /// The protected paths that a push changes.
    pub flagged: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    #[error("denied: {}", .0.label())]
    Denied(ToolDenied),
    #[error(transparent)]
    Roles(BranchLedgerError),
    #[error(transparent)]
    Git(WorktreeGitError),
    #[error(transparent)]
    Ledger(ToolLedgerError),
}

impl ToolExecutor {
    pub async fn prepare(&self, call: &ToolCall) -> Result<Prepared, PrepareError> {
        let slug = self
            .slug(call)
            .await?
            .ok_or(PrepareError::Denied(ToolDenied::HeadNotRecorded))?;
        let mut prepared = Prepared {
            mirror_dir: self.ports.git.mirror_dir(&slug),
            flagged: Vec::new(),
        };
        let Operation::GitPush { head_sha } = &call.request.operation else {
            return Ok(prepared);
        };
        self.require_recorded(&slug, call, head_sha).await?;

        let changes = self.changes(&slug, call, head_sha).await?;
        let workflows = workflow_changes(&changes);
        if !workflows.is_empty() {
            return Err(PrepareError::Denied(ToolDenied::ProtectedWorkflowChange(
                workflows,
            )));
        }
        prepared.flagged = self.protected(call, &changes).await?;
        Ok(prepared)
    }

    /// The protected paths of a push that happened already, so without the checks before one.
    pub(super) async fn pushed_flags(
        &self,
        call: &ToolCall,
        head_sha: &str,
    ) -> Result<Vec<String>, PrepareError> {
        let slug = self.slug(call).await?.ok_or_else(|| {
            PrepareError::Ledger(ToolLedgerError("the project has no slug".into()))
        })?;
        let changes = self.changes(&slug, call, head_sha).await?;
        self.protected(call, &changes).await
    }

    async fn slug(&self, call: &ToolCall) -> Result<Option<String>, PrepareError> {
        self.ports
            .roles
            .project_slug(call.project_id)
            .await
            .map_err(PrepareError::Roles)
    }

    async fn changes(
        &self,
        slug: &str,
        call: &ToolCall,
        head_sha: &str,
    ) -> Result<Vec<ChangedPath>, PrepareError> {
        self.ports
            .git
            .changes(slug, &call.source_revision, head_sha)
            .await
            .map_err(PrepareError::Git)
    }

    async fn protected(
        &self,
        call: &ToolCall,
        changes: &[ChangedPath],
    ) -> Result<Vec<String>, PrepareError> {
        let patterns = self
            .ports
            .ledger
            .protected_patterns(call.project_id)
            .await
            .map_err(PrepareError::Ledger)?;
        let protected = ProtectedPaths::new(&patterns)
            .map_err(|error| PrepareError::Ledger(ToolLedgerError(Box::new(error))))?;
        Ok(protected.changed(changes))
    }

    /// Developer and QA push their own recorded head. Integration pushes a commit that holds
    /// both recorded heads.
    async fn require_recorded(
        &self,
        slug: &str,
        call: &ToolCall,
        head_sha: &str,
    ) -> Result<(), PrepareError> {
        let denied = || PrepareError::Denied(ToolDenied::HeadNotRecorded);
        let own = match call.request.role {
            OperationRole::Developer => Some(Role::Developer),
            OperationRole::Qa => Some(Role::Qa),
            OperationRole::Integration => None,
        };
        if let Some(role) = own {
            let recorded = self.recorded_head(call, role).await?;
            return (recorded == head_sha).then_some(()).ok_or_else(denied);
        }
        let git = &self.ports.git;
        let mut heads = Vec::new();
        for role in [Role::Developer, Role::Qa] {
            heads.push(self.recorded_head(call, role).await?);
        }
        if !git
            .has_commit(slug, head_sha)
            .await
            .map_err(PrepareError::Git)?
        {
            return Err(denied());
        }
        for head in heads {
            if !git
                .is_ancestor(slug, &head, head_sha)
                .await
                .map_err(PrepareError::Git)?
            {
                return Err(denied());
            }
        }
        Ok(())
    }

    /// The recorded head of a role that has done work.
    async fn recorded_head(&self, call: &ToolCall, role: Role) -> Result<String, PrepareError> {
        self.ports
            .roles
            .find(call.project_id, call.run_id, role)
            .await
            .map_err(PrepareError::Roles)?
            .filter(|row| row.head_sha != row.base_sha)
            .map(|row| row.head_sha)
            .ok_or(PrepareError::Denied(ToolDenied::HeadNotRecorded))
    }
}
