//! Submitting a call and performing an accepted one with a token for that operation alone.

use std::sync::Arc;

use olympus_domain::{
    domain::actor::Actor,
    redact::{Redactor, Surface},
    tools::{EvidenceClass, Operation, ToolDenied, ToolRequest},
};
use serde_json::Value;
use uuid::Uuid;

use super::{
    github::{GithubApi, RemoteBranches, WriteError},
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
    /// The call stays `performing`: the write may have happened, or another caller holds its
    /// key. Recovery reads before anything is sent again.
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

impl ToolError {
    /// What may be logged.
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Prepare(_) => "prepare",
            Self::Ledger(_) => "ledger",
        }
    }
}

pub struct ToolExecutor {
    pub(super) ports: ToolPorts,
    redactor: Redactor,
    pub(super) actor: Actor,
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
        let prepared = match self.prepare(&call).await {
            Ok(prepared) => prepared,
            Err(PrepareError::Denied(denied)) => {
                ledger.deny(&self.actor, &call, &denied).await?;
                return Ok(Some(CallEnd::Denied {
                    id: call.id,
                    denied,
                }));
            }
            Err(error) => return Err(ToolError::Prepare(error)),
        };
        Ok(Some(self.reserve_and_send(&call, &prepared).await?.end))
    }

    /// Takes a token for the operation and makes exactly one write.
    pub async fn perform(
        &self,
        call: &ToolCall,
        prepared: &Prepared,
    ) -> Result<WriteResult, WriteError> {
        let token = self.token(call).await.map_err(WriteError::NotSent)?;
        self.write(&token, call, prepared).await
    }
}
