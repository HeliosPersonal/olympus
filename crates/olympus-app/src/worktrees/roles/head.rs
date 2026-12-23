//! Checks the head of a role and records it.

use olympus_domain::{
    domain::actor::Actor,
    workflow::scope::{ChangedPath, ScopeRules, check_changes, check_links},
};

use super::{HeadRecord, RoleWorktrees, WorktreeError, conflict};
use crate::worktrees::ports::{BranchLedgerError, RoleBranchRow};

const MAX_CHANGES: usize = 5000;

/// The size of a head above which it is refused before it is compared with its base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadLimits {
    pub max_tree_entries: usize,
    /// Of the blobs that the head adds or changes.
    pub max_inflated_bytes: u64,
}

impl Default for HeadLimits {
    fn default() -> Self {
        Self {
            max_tree_entries: 100_000,
            max_inflated_bytes: 512 * 1024 * 1024,
        }
    }
}

impl RoleWorktrees {
    /// Checks the recorded head of a role again, with the limits that held when it was recorded.
    pub async fn recheck(
        &self,
        slug: &str,
        row: &RoleBranchRow,
        rules: &ScopeRules,
    ) -> Result<Vec<ChangedPath>, WorktreeError> {
        self.check_head(slug, row, &row.head_sha, rules).await
    }

    /// Checks a commit of the mirror against the role branch and writes nothing.
    pub(super) async fn check_head(
        &self,
        slug: &str,
        row: &RoleBranchRow,
        head_sha: &str,
        rules: &ScopeRules,
    ) -> Result<Vec<ChangedPath>, WorktreeError> {
        if !self.git.is_ancestor(slug, &row.head_sha, head_sha).await? {
            return Err(WorktreeError::NotDescendant);
        }
        if head_sha == row.base_sha {
            return Err(WorktreeError::NoCommits);
        }
        let HeadLimits {
            max_tree_entries,
            max_inflated_bytes,
        } = self.limits;
        let tree = self
            .git
            .scan_tree(slug, &row.base_sha, head_sha, max_tree_entries)
            .await?;
        if tree.entries > max_tree_entries {
            return Err(WorktreeError::TooManyTreeEntries(max_tree_entries));
        }
        if tree.inflated_bytes > max_inflated_bytes {
            return Err(WorktreeError::InflatedTooLarge(max_inflated_bytes));
        }
        let changed = self.git.changes(slug, &row.base_sha, head_sha).await?;
        if changed.len() > MAX_CHANGES {
            return Err(WorktreeError::TooManyChanges(changed.len()));
        }
        let mut violations = check_changes(rules, row.role, &changed)
            .err()
            .unwrap_or_default();
        violations.extend(check_links(rules, row.role, &tree.changed_links));
        if !violations.is_empty() {
            return Err(WorktreeError::Scope(violations));
        }
        Ok(changed)
    }

    pub(super) async fn store_head(
        &self,
        actor: &Actor,
        row: &RoleBranchRow,
        head_sha: String,
        changes: usize,
    ) -> Result<HeadRecord, WorktreeError> {
        let files_changed =
            i32::try_from(changes).map_err(|_| WorktreeError::TooManyChanges(changes))?;
        let recorded = match self
            .roles
            .record_head(actor, row, &head_sha, files_changed)
            .await
        {
            Err(BranchLedgerError::HeadMoved) => {
                return Err(conflict("another head was recorded meanwhile"));
            }
            recorded => recorded?,
        };
        Ok(HeadRecord {
            role_branch_id: row.id,
            head_sha,
            files_changed,
            recorded,
        })
    }
}
