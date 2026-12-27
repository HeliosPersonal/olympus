//! The bundle that a Job starts from. For the developer and QA it is their role branch, checked
//! again and rebuilt, so that a stopped attempt leaves nothing behind.

use std::path::PathBuf;

use olympus_domain::{evidence::VerdictRow, workflow::roles::Role, workflow::scope::ScopeRules};

use super::{
    DeliverySteps,
    agent::AgentStep,
    step::{Halt, actor, permanent, transient},
};
use crate::{
    execution::Claim,
    verification::CurrentVerdictError,
    worktrees::{
        ports::WorktreeGitError,
        roles::{RoleWorktree, RoleWorktreeSpec, WorktreeError},
    },
};

/// What the Job clones.
pub(super) struct Workspace {
    pub bundle: Vec<u8>,
    /// Where the Job starts when that is not the source revision.
    pub resume_sha: Option<String>,
    /// The checkout of the developer or QA, which takes the result.
    pub worktree: Option<RoleWorktree>,
    /// The verdict that the Oracle reviews.
    pub verdict: Option<VerdictRow>,
}

impl DeliverySteps {
    pub(super) async fn workspace(&self, step: &AgentStep<'_>) -> Result<Workspace, Halt> {
        match step.role {
            Role::Developer | Role::Qa => self.role_workspace(step).await,
            Role::Explorer | Role::Analyst => {
                let bundle = self
                    .commit_bundle(step, &step.facts.source_revision)
                    .await?;
                Ok(Workspace {
                    bundle,
                    resume_sha: None,
                    worktree: None,
                    verdict: None,
                })
            }
            Role::Oracle => {
                let verdict = self.reviewed_verdict(step).await?;
                let composed = verdict.composed_commit_sha.clone();
                Ok(Workspace {
                    bundle: self.commit_bundle(step, &composed).await?,
                    resume_sha: Some(composed),
                    worktree: None,
                    verdict: Some(verdict),
                })
            }
        }
    }

    async fn commit_bundle(&self, step: &AgentStep<'_>, commit: &str) -> Result<Vec<u8>, Halt> {
        let bundle = self
            .ports
            .sources
            .commit_bundle(&step.facts.project_slug, commit)
            .await;
        match bundle {
            Ok(bundle) => Ok(bundle),
            Err(WorktreeGitError::BundleTooLarge(_)) => {
                Err(self.block(step.claim, "bundle_too_large").await)
            }
            Err(cause) => Err(transient("workspace bundle", &cause)),
        }
    }

    /// The current verdict, passing or failing.
    async fn reviewed_verdict(&self, step: &AgentStep<'_>) -> Result<VerdictRow, Halt> {
        let claim = step.claim;
        let current = self
            .ports
            .verification
            .reader()
            .current_passing_verdict(claim.project_id, claim.run_id)
            .await;
        match current {
            Ok(verdict) => Ok(verdict),
            Err(CurrentVerdictError::Failed(verdict)) => Ok(*verdict),
            Err(CurrentVerdictError::Read(cause)) => Err(transient("verdict", &cause)),
            Err(CurrentVerdictError::None | CurrentVerdictError::Invalidated(_)) => {
                Err(self.block(claim, "verdict_not_current").await)
            }
        }
    }

    async fn role_workspace(&self, step: &AgentStep<'_>) -> Result<Workspace, Halt> {
        let claim = step.claim;
        // A stale worker must not remove the checkout of the live one.
        self.require_live(claim).await?;
        let stale = RoleWorktree {
            project_id: claim.project_id,
            run_id: claim.run_id,
            path: PathBuf::new(),
            branch: String::new(),
            role: step.role,
            base_sha: step.facts.source_revision.clone(),
        };
        if let Err(cause) = self.ports.roles.remove(&stale).await {
            return Err(self.worktree_failure(claim, cause).await);
        }
        let spec = RoleWorktreeSpec {
            project_id: claim.project_id,
            run_id: claim.run_id,
            role: step.role,
            base_revision: step.facts.source_revision.clone(),
        };
        let worktree = match self.ports.roles.create(&actor(claim), &spec).await {
            Ok(worktree) => worktree,
            Err(cause) => return Err(self.worktree_failure(claim, cause).await),
        };
        let resume_sha = self.recorded_head(step, &worktree).await?;
        let out = self.scratch(claim, "workspace.bundle");
        if let Err(cause) = self.ports.roles.create_bundle(&worktree, &out).await {
            self.ports.sources.remove_scratch(&out).await;
            return Err(self.worktree_failure(claim, cause).await);
        }
        let bundle = self.ports.sources.read_scratch(&out).await;
        self.ports.sources.remove_scratch(&out).await;
        Ok(Workspace {
            bundle: bundle.map_err(|cause| transient("workspace bundle", &cause))?,
            resume_sha,
            worktree: Some(worktree),
            verdict: None,
        })
    }

    /// The head of the role, after recording one that an earlier attempt left unrecorded.
    /// A head that is refused here never pays for another Job.
    async fn recorded_head(
        &self,
        step: &AgentStep<'_>,
        worktree: &RoleWorktree,
    ) -> Result<Option<String>, Halt> {
        let claim = step.claim;
        let rules = ScopeRules::default_acceptance();
        let actor = actor(claim);
        let recorded = self.ports.roles.record_head(&actor, worktree, &rules);
        match recorded.await {
            Ok(head) => Ok(Some(head.head_sha).filter(|head| *head != worktree.base_sha)),
            Err(WorktreeError::NoCommits) => Ok(None),
            Err(WorktreeError::Scope(_)) => Err(self.block(claim, "scope_violation").await),
            Err(
                WorktreeError::NotDescendant
                | WorktreeError::TooManyChanges(_)
                | WorktreeError::TooManyTreeEntries(_)
                | WorktreeError::InflatedTooLarge(_),
            ) => Err(self.block(claim, "untrusted_result").await),
            Err(cause) => Err(self.worktree_failure(claim, cause).await),
        }
    }

    async fn worktree_failure(&self, claim: &Claim, cause: WorktreeError) -> Halt {
        match cause {
            WorktreeError::Git(WorktreeGitError::BundleTooLarge(_)) => {
                self.block(claim, "bundle_too_large").await
            }
            WorktreeError::Conflict(_) | WorktreeError::Git(_) | WorktreeError::Ledger(_) => {
                transient("role worktree", &cause)
            }
            cause => permanent(&format!("role worktree: {cause}")),
        }
    }

    pub(super) fn scratch(&self, claim: &Claim, name: &str) -> PathBuf {
        self.ports
            .sources
            .scratch_path(&format!("{}-{name}", claim.attempt_id))
    }
}
