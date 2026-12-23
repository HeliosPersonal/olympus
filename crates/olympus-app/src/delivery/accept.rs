//! Takes the work of a successful result: the document of the explorer or the analyst, or the
//! commits of the developer or QA.

use std::sync::Arc;

use olympus_domain::workflow::{roles::Role, scope::ScopeRules};
use serde::de::DeserializeOwned;
use serde_json::json;

use super::{
    DeliverySteps,
    agent::AgentStep,
    result::{Produced, has_nul, storable_json},
    step::{Halt, actor, permanent, transient},
    workspace::Workspace,
};
use crate::{
    workflow::{
        analyst_brief::{BriefSubmission, BriefSubmitError, SubmitBrief},
        context_pack::{ContextPackSubmission, SubmitContextPack, SubmitError},
    },
    worktrees::{
        ports::WorktreeGitError,
        roles::{RoleWorktree, WorktreeError},
    },
};

impl DeliverySteps {
    pub(super) async fn accept(
        &self,
        step: &AgentStep<'_>,
        workspace: &Workspace,
        produced: &Produced,
    ) -> Result<(), Halt> {
        match step.role {
            Role::Explorer | Role::Analyst => {
                self.record_result(step, workspace, produced).await?;
                self.submit_document(step, produced).await
            }
            Role::Developer | Role::Qa => self.accept_commits(step, workspace, produced).await,
            Role::Oracle => self.record_result(step, workspace, produced).await,
        }
    }

    /// The data of the result as a document. What cannot be accepted fails for good, so that
    /// it pays for no second Job.
    fn document<T: DeserializeOwned>(&self, produced: &Produced) -> Result<T, Halt> {
        let data = produced
            .body
            .data
            .as_ref()
            .filter(|data| !has_nul(data))
            .ok_or_else(|| permanent("the result has no usable data"))?;
        serde_json::from_value(storable_json(&self.redactor, data))
            .map_err(|_| permanent("the data of the result is not the document of the role"))
    }

    async fn submit_document(&self, step: &AgentStep<'_>, produced: &Produced) -> Result<(), Halt> {
        let claim = step.claim;
        let (briefs, catalog, store) = (
            self.ports.briefs.clone(),
            self.ports.catalog.clone(),
            self.ports.store.clone(),
        );
        let rejected = || permanent("the document of the result is rejected");
        if step.role == Role::Explorer {
            let command = SubmitContextPack {
                project_id: claim.project_id,
                run_id: claim.run_id,
                explorer_attempt_id: Some(claim.attempt_id),
                doc: self.document(produced)?,
            };
            let (repo, _) = self.ports.sources.repo(&step.facts.project_slug);
            let submission =
                ContextPackSubmission::new(briefs, catalog, store, repo, Arc::clone(&self.clock));
            return match submission.execute(&actor(claim), command).await {
                Ok(_) => Ok(()),
                Err(SubmitError::Rejected(_) | SubmitError::RunNotFound) => Err(rejected()),
                Err(cause) => Err(transient("context pack submission", &cause)),
            };
        }
        let command = SubmitBrief {
            project_id: claim.project_id,
            run_id: claim.run_id,
            analyst_attempt_id: Some(claim.attempt_id),
            expected_current_revision: None,
            reason: "initial".to_owned(),
            doc: self.document(produced)?,
        };
        let submission = BriefSubmission::new(briefs, catalog, store, Arc::clone(&self.clock));
        match submission.execute(&actor(claim), command).await {
            Ok(_) => Ok(()),
            Err(BriefSubmitError::Rejected(_) | BriefSubmitError::RunNotFound) => Err(rejected()),
            Err(cause) => Err(transient("brief submission", &cause)),
        }
    }

    /// The bundle is imported before the findings are stored, so that a refused one leaves
    /// nothing of the result.
    async fn accept_commits(
        &self,
        step: &AgentStep<'_>,
        workspace: &Workspace,
        produced: &Produced,
    ) -> Result<(), Halt> {
        let claim = step.claim;
        let worktree = workspace
            .worktree
            .as_ref()
            .ok_or_else(|| permanent("the role has no worktree"))?;
        let mut contributed = workspace.resume_sha.is_some();
        if let Some(bundle) = &produced.bundle {
            self.require_live(claim).await?;
            contributed |= self.import(step, worktree, bundle).await?;
        }
        self.record_result(step, workspace, produced).await?;
        if contributed {
            return Ok(());
        }
        if claim.attempt_no < step.facts.step_max_attempts {
            return Err(transient(
                "missing contribution",
                &"the role changed nothing",
            ));
        }
        let role = step.role.as_str();
        let detail = json!({"role": role, "responsible": role});
        Err(self.block_with(claim, "missing_contribution", detail).await)
    }

    /// Whether the bundle moved the role branch.
    async fn import(
        &self,
        step: &AgentStep<'_>,
        worktree: &RoleWorktree,
        bundle: &[u8],
    ) -> Result<bool, Halt> {
        let claim = step.claim;
        let path = self.scratch(claim, "result.bundle");
        let sources = &self.ports.sources;
        if let Err(cause) = sources.write_scratch(&path, bundle).await {
            sources.remove_scratch(&path).await;
            return Err(transient("result bundle", &cause));
        }
        let rules = ScopeRules::default_acceptance();
        let imported = self
            .ports
            .roles
            .import_bundle(&actor(claim), worktree, &path, &rules)
            .await;
        sources.remove_scratch(&path).await;
        match imported {
            Ok(_) => Ok(true),
            Err(WorktreeError::NoCommits) => Ok(false),
            Err(WorktreeError::Scope(_)) => Err(self.block(claim, "scope_violation").await),
            Err(
                WorktreeError::NotDescendant
                | WorktreeError::TooManyChanges(_)
                | WorktreeError::TooManyTreeEntries(_)
                | WorktreeError::InflatedTooLarge(_)
                | WorktreeError::Git(
                    WorktreeGitError::BadBundle(_) | WorktreeGitError::BundleTooLarge(_),
                ),
            ) => Err(self.block(claim, "untrusted_result").await),
            Err(cause) => {
                if let Err(left) = self.ports.roles.remove(worktree).await {
                    tracing::warn!(cause = %left, "the role worktree was not removed");
                }
                Err(transient("result import", &cause))
            }
        }
    }
}
