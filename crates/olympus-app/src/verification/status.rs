//! Reads whether a stored verdict still counts. Writes nothing and runs no check.

use std::sync::Arc;

use olympus_domain::{
    evidence::{
        GitFacts, InvalidationReason, StatusFacts, VerdictOutcome, VerdictRow, VerdictStatus,
        verdict_status, verify_ref,
    },
    ids::{ProjectId, RunId},
    workflow::roles::Role,
};

use super::ports::{
    CompositionRepository, CurrentBrief, Merge, VerificationInputs, VerificationLedger,
    VerificationLedgerError,
};
use crate::worktrees::ports::{BranchLedgerError, RoleBranches, WorktreeGitError};

#[derive(Debug, thiserror::Error)]
pub enum ReadVerdictError {
    #[error("the run does not exist or has no brief")]
    RunNotFound,
    #[error(transparent)]
    Git(WorktreeGitError),
    #[error(transparent)]
    Roles(BranchLedgerError),
    #[error(transparent)]
    Ledger(VerificationLedgerError),
}

#[derive(Debug, thiserror::Error)]
pub enum CurrentVerdictError {
    #[error("the run has no verdict")]
    None,
    #[error("the verdict no longer counts: {0:?}")]
    Invalidated(Vec<InvalidationReason>),
    #[error("the current verdict is not a pass")]
    Failed(Box<VerdictRow>),
    #[error(transparent)]
    Read(ReadVerdictError),
}

/// The only way to ask whether a run is verified. A stored outcome alone says nothing.
pub struct VerdictReader {
    ledger: Arc<dyn VerificationLedger>,
    roles: Arc<dyn RoleBranches>,
    composition: Arc<dyn CompositionRepository>,
}

/// What a run holds now.
struct Now {
    inputs: VerificationInputs,
    brief: CurrentBrief,
    developer_head: String,
    qa_head: String,
}

impl VerdictReader {
    pub fn new(
        ledger: Arc<dyn VerificationLedger>,
        roles: Arc<dyn RoleBranches>,
        composition: Arc<dyn CompositionRepository>,
    ) -> Self {
        Self {
            ledger,
            roles,
            composition,
        }
    }

    /// The brief and the heads. A role without a branch counts as the base of `verdict`.
    async fn now(&self, verdict: &VerdictRow) -> Result<Now, ReadVerdictError> {
        let (project, run) = (verdict.project_id, verdict.run_id);
        let inputs = self
            .ledger
            .inputs(project, run)
            .await
            .map_err(ReadVerdictError::Ledger)?
            .ok_or(ReadVerdictError::RunNotFound)?;
        let brief = inputs.brief.clone().ok_or(ReadVerdictError::RunNotFound)?;
        let head = async |role| {
            let row = self
                .roles
                .find(project, run, role)
                .await
                .map_err(ReadVerdictError::Roles)?;
            Ok(row.map_or_else(|| verdict.base_sha.clone(), |row| row.head_sha))
        };
        Ok(Now {
            developer_head: head(Role::Developer).await?,
            qa_head: head(Role::Qa).await?,
            brief,
            inputs,
        })
    }

    async fn git_facts(
        &self,
        slug: &str,
        verdict: &VerdictRow,
    ) -> Result<GitFacts, ReadVerdictError> {
        let merged = self
            .composition
            .merge_tree(
                slug,
                &verdict.base_sha,
                &verdict.developer_sha,
                &verdict.qa_sha,
            )
            .await
            .map_err(ReadVerdictError::Git)?;
        let reference = verify_ref(verdict.run_id, &verdict.composed_commit_sha);
        let pinned = self
            .composition
            .resolve(slug, &reference)
            .await
            .map_err(ReadVerdictError::Git)?;
        Ok(GitFacts {
            recomputed_tree: match merged {
                Merge::Clean { tree_sha } => Some(tree_sha),
                Merge::Conflicts(_) => None,
            },
            pinned,
        })
    }

    async fn status_at(
        &self,
        verdict: &VerdictRow,
        now: &Now,
    ) -> Result<VerdictStatus, ReadVerdictError> {
        let facts = StatusFacts {
            brief_id: now.brief.id,
            brief_revision: now.brief.revision,
            developer_head: now.developer_head.clone(),
            qa_head: now.qa_head.clone(),
            git: Some(self.git_facts(&now.inputs.project_slug, verdict).await?),
        };
        Ok(verdict_status(verdict, &facts))
    }

    /// Compares the verdict with the brief, the heads and the mirror.
    pub async fn status(&self, verdict: &VerdictRow) -> Result<VerdictStatus, ReadVerdictError> {
        let now = self.now(verdict).await?;
        self.status_at(verdict, &now).await
    }

    /// The `pass` verdict of the current brief and heads, else why there is none.
    pub async fn current_passing_verdict(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<VerdictRow, CurrentVerdictError> {
        let read = |failure| CurrentVerdictError::Read(ReadVerdictError::Ledger(failure));
        let newest = self
            .ledger
            .by_run(project, run)
            .await
            .map_err(read)?
            .into_iter()
            .next()
            .ok_or(CurrentVerdictError::None)?;
        let now = self.now(&newest).await.map_err(CurrentVerdictError::Read)?;
        // Not the newest row: a slow writer of old inputs must not hide the current verdict.
        let row = self
            .ledger
            .for_inputs(run, now.brief.id, &now.developer_head, &now.qa_head)
            .await
            .map_err(read)?
            .unwrap_or(newest);
        match self
            .status_at(&row, &now)
            .await
            .map_err(CurrentVerdictError::Read)?
        {
            VerdictStatus::Invalidated(reasons) => Err(CurrentVerdictError::Invalidated(reasons)),
            VerdictStatus::Current if row.outcome != VerdictOutcome::Pass => {
                Err(CurrentVerdictError::Failed(Box::new(row)))
            }
            VerdictStatus::Current => Ok(row),
        }
    }
}
