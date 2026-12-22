//! Submitting a call and performing an accepted one with a token for that operation alone.

use std::{collections::BTreeMap, sync::Arc};

use olympus_domain::{
    domain::actor::Actor,
    redact::{Redactor, Surface},
    tools::{EvidenceClass, Operation, ToolDenied, ToolRequest, ci_input, required_permissions},
};
use serde_json::Value;
use uuid::Uuid;

use super::{
    github::{
        BranchPush, GithubApi, GithubError, NewPullRequest, PullRequestPatch, RemoteBranches,
        WriteError,
    },
    ports::{Submission, Taken, ToolCall, ToolLedger, ToolLedgerError, WriteResult},
    prepare::{PrepareError, Prepared},
};
use crate::{
    execution::Claim,
    worktrees::ports::{RoleBranches, WorktreeRepository},
};

pub struct ToolPorts {
    pub ledger: Arc<dyn ToolLedger>,
    pub github: Arc<dyn GithubApi>,
    pub remote: Arc<dyn RemoteBranches>,
    pub roles: Arc<dyn RoleBranches>,
    pub git: Arc<dyn WorktreeRepository>,
}

/// How a taken call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallEnd {
    Succeeded {
        id: Uuid,
        result: Value,
    },
    Failed {
        id: Uuid,
        reason: &'static str,
    },
    Denied {
        id: Uuid,
        denied: ToolDenied,
    },
    /// The write may have happened. The call stays `performing` and is not sent again.
    Unknown {
        id: Uuid,
        reason: &'static str,
    },
}

impl CallEnd {
    /// An acknowledgement of a tool, whatever the end.
    pub fn evidence_class(&self) -> EvidenceClass {
        EvidenceClass::ToolAcknowledgement
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// Never `PrepareError::Denied`.
    #[error(transparent)]
    Prepare(PrepareError),
    #[error(transparent)]
    Ledger(#[from] ToolLedgerError),
}

pub struct ToolExecutor {
    pub(super) ports: ToolPorts,
    redactor: Redactor,
    actor: Actor,
}

impl ToolExecutor {
    pub fn new(ports: ToolPorts, redactor: Redactor, actor: Actor) -> Self {
        Self {
            ports,
            redactor,
            actor,
        }
    }

    /// Redacts the pull request text first, so that it is stored, compared and sent redacted.
    pub async fn submit(
        &self,
        claim: &Claim,
        mut request: ToolRequest,
    ) -> Result<Submission, ToolLedgerError> {
        let redact = |text: &mut String| {
            *text = self.redactor.redact(Surface::PullRequestBody, text);
        };
        match &mut request.operation {
            Operation::PrOpen { title, body, .. } => {
                redact(title);
                redact(body);
            }
            Operation::PrUpdate { title, body, .. } => {
                title.iter_mut().chain(body).for_each(redact);
            }
            Operation::GitPush { .. } | Operation::CiStart { .. } => {}
        }
        self.ports.ledger.submit(&self.actor, claim, &request).await
    }

    /// Takes the oldest accepted call and performs it.
    pub async fn execute_next(&self) -> Result<Option<CallEnd>, ToolError> {
        let ledger = &self.ports.ledger;
        let call = match ledger.take_next(&self.actor).await? {
            None => return Ok(None),
            Some(Taken::Denied { id, denied }) => {
                return Ok(Some(CallEnd::Denied { id, denied }));
            }
            Some(Taken::Call(call)) => call,
        };
        let id = call.id;
        let prepared = match self.prepare(&call).await {
            Ok(prepared) => prepared,
            Err(PrepareError::Denied(denied)) => {
                ledger.deny(&self.actor, &call, &denied).await?;
                return Ok(Some(CallEnd::Denied { id, denied }));
            }
            Err(error) => return Err(ToolError::Prepare(error)),
        };
        let end = match self.perform(&call, &prepared).await {
            Ok(result) => {
                ledger
                    .complete(&self.actor, &call, &result, &prepared.flagged)
                    .await?;
                CallEnd::Succeeded {
                    id,
                    result: result.to_json(),
                }
            }
            Err(WriteError::NotSent(error) | WriteError::Refused(error)) => {
                let reason = error.label();
                ledger.fail(&self.actor, &call, reason).await?;
                CallEnd::Failed { id, reason }
            }
            Err(WriteError::Unknown(error)) => {
                let reason = error.label();
                tracing::warn!(call = %id, reason, "the outcome of a tool call is unknown");
                CallEnd::Unknown { id, reason }
            }
        };
        Ok(Some(end))
    }

    /// Takes a token for the operation and makes exactly one write.
    pub async fn perform(
        &self,
        call: &ToolCall,
        prepared: &Prepared,
    ) -> Result<WriteResult, WriteError> {
        let request = &call.request;
        let github = &self.ports.github;
        let token = github
            .installation_token(
                &request.repository,
                &required_permissions(request.operation.kind()),
            )
            .await
            .map_err(WriteError::NotSent)?;
        match &request.operation {
            Operation::GitPush { head_sha } => {
                let push = BranchPush {
                    mirror_dir: &prepared.mirror_dir,
                    branch: &request.branch,
                    head_sha,
                };
                self.ports
                    .remote
                    .push(&token, &push)
                    .await
                    .map_err(written)?;
                Ok(WriteResult::Pushed {
                    branch: request.branch.clone(),
                    head_sha: head_sha.clone(),
                })
            }
            Operation::PrOpen { base, title, body } => {
                let new = NewPullRequest {
                    head: &request.branch,
                    base,
                    title,
                    body,
                };
                github
                    .create_pull_request(&token, &new)
                    .await
                    .map(WriteResult::Opened)
                    .map_err(written)
            }
            Operation::PrUpdate {
                number,
                title,
                body,
            } => {
                let patch = PullRequestPatch {
                    title: title.as_deref(),
                    body: body.as_deref(),
                };
                github
                    .update_pull_request(&token, *number, &patch)
                    .await
                    .map(WriteResult::Updated)
                    .map_err(written)
            }
            Operation::CiStart { workflow, head_sha } => {
                let key = ci_input(call.run_id, &call.node_key, call.iteration, head_sha);
                let inputs = BTreeMap::from([
                    ("olympus_operation_key".to_owned(), key.clone()),
                    ("source_sha".to_owned(), head_sha.clone()),
                    ("olympus_run_id".to_owned(), call.run_id.to_string()),
                ]);
                let workflow_run_id = github
                    .dispatch_workflow(&token, workflow, &request.branch, &inputs)
                    .await
                    .map_err(written)?;
                Ok(WriteResult::CiStarted {
                    operation_key: key,
                    workflow_run_id,
                })
            }
        }
    }
}

/// What the failure of a write means.
fn written(error: GithubError) -> WriteError {
    if error.is_definite() {
        WriteError::Refused(error)
    } else {
        WriteError::Unknown(error)
    }
}
