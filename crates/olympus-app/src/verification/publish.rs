//! Asks for the push of a passing composed head to the integration branch of the run. The tool
//! worker performs it.

use chrono::TimeDelta;
use olympus_domain::{
    domain::actor::Actor,
    evidence::{InvalidationReason, VerdictOutcome, VerdictRow, VerdictStatus},
    tools::{CI_ENVIRONMENT, Operation, OperationRole, ToolDenied, ToolRequest},
    workflow::role_branch::integration_branch_name,
};
use uuid::Uuid;

use super::{VerificationService, ports::VerificationLedgerError, status::ReadVerdictError};
use crate::{
    execution::Claim,
    tools::{GrantError, Submission, ToolLedgerError},
};

/// The call that pushes the composed head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publication {
    pub call_id: Uuid,
    pub branch: String,
    pub head_sha: String,
    /// The state of the tool call.
    pub state: String,
}

#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("the run has no such verdict")]
    UnknownVerdict,
    #[error("the verdict is not a pass")]
    NotPassing,
    #[error("the verdict no longer counts: {0:?}")]
    Invalidated(Vec<InvalidationReason>),
    #[error("a push of another head of the run is still open")]
    PushInFlight,
    #[error(transparent)]
    Grant(GrantError),
    #[error("denied: {}", .0.label())]
    Denied(ToolDenied),
    #[error(transparent)]
    Read(ReadVerdictError),
    #[error(transparent)]
    Tools(ToolLedgerError),
    #[error(transparent)]
    Ledger(VerificationLedgerError),
}

impl VerificationService {
    /// The verdict of the run of the claim, if it passed and still counts.
    async fn publishable(
        &self,
        claim: &Claim,
        verdict_id: Uuid,
    ) -> Result<VerdictRow, PublishError> {
        let verdict = self
            .ports
            .ledger
            .get(claim.project_id, verdict_id)
            .await
            .map_err(PublishError::Ledger)?
            .filter(|verdict| verdict.run_id == claim.run_id)
            .ok_or(PublishError::UnknownVerdict)?;
        if verdict.outcome != VerdictOutcome::Pass {
            return Err(PublishError::NotPassing);
        }
        match self
            .reader
            .status(&verdict)
            .await
            .map_err(PublishError::Read)?
        {
            VerdictStatus::Current => Ok(verdict),
            VerdictStatus::Invalidated(reasons) => Err(PublishError::Invalidated(reasons)),
        }
    }

    /// Submits a `git_push` of the composed commit, once for each attempt. `actor` is the
    /// orchestrator, and the caller keeps the claim live until the call ends.
    pub async fn publish(
        &self,
        actor: &Actor,
        claim: &Claim,
        verdict_id: Uuid,
        repository: &str,
    ) -> Result<Publication, PublishError> {
        let verdict = self.publishable(claim, verdict_id).await?;
        let head_sha = verdict.composed_commit_sha;
        // One live integration claim per run is assumed: this check does not lock.
        let open = self
            .ports
            .ledger
            .open_integration_push(claim.run_id)
            .await
            .map_err(PublishError::Ledger)?;
        if open.iter().any(|head| *head != head_sha) {
            return Err(PublishError::PushInFlight);
        }
        let inputs = self
            .ports
            .ledger
            .inputs(claim.project_id, claim.run_id)
            .await
            .map_err(PublishError::Ledger)?
            .ok_or(PublishError::Read(ReadVerdictError::RunNotFound))?;
        let branch = integration_branch_name(&inputs.task_key, claim.run_id)
            .ok_or(PublishError::Denied(ToolDenied::BranchNotPermitted))?;
        let grant = self
            .ports
            .tools
            .issue_grant(
                actor,
                claim,
                OperationRole::Integration,
                repository,
                TimeDelta::hours(1),
            )
            .await
            .map_err(PublishError::Grant)?;
        let request = ToolRequest {
            request_id: format!("verify-push-{head_sha}"),
            grant_id: grant.id,
            role: OperationRole::Integration,
            repository: repository.to_owned(),
            environment: CI_ENVIRONMENT.to_owned(),
            version: grant.version,
            worktree: None,
            branch: branch.clone(),
            operation: Operation::GitPush {
                head_sha: head_sha.clone(),
            },
        };
        let (call_id, state) = match self
            .ports
            .tools
            .submit(actor, claim, &request)
            .await
            .map_err(PublishError::Tools)?
        {
            Submission::Accepted(id) => (id, "accepted".to_owned()),
            Submission::Existing { id, state } => (id, state),
            Submission::Denied(denied) => return Err(PublishError::Denied(denied)),
        };
        Ok(Publication {
            call_id,
            branch,
            head_sha,
            state,
        })
    }
}
