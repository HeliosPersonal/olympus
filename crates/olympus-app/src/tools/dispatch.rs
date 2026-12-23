//! What a first attempt and recovery share: the token, the read of the target, the reservation,
//! one counted write and what its outcome means.

use std::collections::BTreeMap;

use olympus_domain::tools::{
    Judgement, Observed, ObservedPull, Operation, ci_input, expected_revision, judge,
    required_permissions,
};

use super::{
    execute::{CallEnd, ToolError, ToolExecutor},
    github::{
        BranchPush, GithubError, InstallationToken, NewPullRequest, PullRequestInfo,
        PullRequestPatch, WriteError,
    },
    operations::{DispatchGate, OperationRecord, Reservation},
    ports::{ToolCall, WriteResult},
    prepare::Prepared,
};

/// Where the call of a pass ended up, as recovery counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tally {
    Confirmed,
    Blocked,
    Failed,
    /// The call is still `performing`.
    Open,
}

pub(super) struct Done {
    pub end: CallEnd,
    pub tally: Tally,
    /// Whether this pass made a write.
    pub sent: bool,
}

impl Done {
    fn new(end: CallEnd, tally: Tally) -> Self {
        Self {
            end,
            tally,
            sent: false,
        }
    }

    pub fn open(call: &ToolCall, reason: &'static str) -> Self {
        Self::new(
            CallEnd::Unknown {
                id: call.id,
                reason,
            },
            Tally::Open,
        )
    }

    pub fn confirmed(call: &ToolCall, result: &WriteResult) -> Self {
        let end = CallEnd::Succeeded {
            id: call.id,
            result: result.to_json(),
        };
        Self::new(end, Tally::Confirmed)
    }

    pub fn failed(call: &ToolCall, reason: &'static str) -> Self {
        Self::new(
            CallEnd::Failed {
                id: call.id,
                reason,
            },
            Tally::Failed,
        )
    }

    /// Answers `false` of the guard as an open call.
    pub fn blocked(call: &ToolCall, reason: &'static str, held: bool) -> Self {
        if !held {
            return Self::open(call, IN_PROGRESS);
        }
        Self::new(
            CallEnd::Failed {
                id: call.id,
                reason,
            },
            Tally::Blocked,
        )
    }

    /// The operation had ended before the call reached it.
    fn settled(end: CallEnd) -> Self {
        let tally = match end {
            CallEnd::Succeeded { .. } => Tally::Confirmed,
            // A blocked key or a request that does not match it.
            CallEnd::Failed { .. } => Tally::Blocked,
            CallEnd::Denied { .. } => Tally::Failed,
            CallEnd::Unknown { .. } => Tally::Open,
        };
        Self::new(end, tally)
    }
}

pub(super) const IN_PROGRESS: &str = "in_progress";

/// The target as it is, and the result of the operation should it be applied.
pub(super) struct Read {
    pub observed: Observed,
    pub found: Option<WriteResult>,
}

fn observed_pull(info: &PullRequestInfo) -> Observed {
    Observed::Pull(Some(ObservedPull {
        base_ref: info.base_ref.clone(),
        title: info.title.clone(),
        body: info.body.clone(),
        updated_at: info.updated_at,
    }))
}

impl ToolExecutor {
    /// One token for the read and the write of the operation.
    pub(super) async fn token(&self, call: &ToolCall) -> Result<InstallationToken, GithubError> {
        let request = &call.request;
        self.ports
            .github
            .installation_token(
                &request.repository,
                &required_permissions(request.operation.kind()),
            )
            .await
    }

    pub(super) async fn read_target(
        &self,
        token: &InstallationToken,
        call: &ToolCall,
    ) -> Result<Read, GithubError> {
        let github = &self.ports.github;
        let branch = &call.request.branch;
        let read = match &call.request.operation {
            Operation::GitPush { head_sha } => {
                let head = github.branch_head(token, branch).await?;
                let found = (head.as_ref() == Some(head_sha)).then(|| WriteResult::Pushed {
                    branch: branch.clone(),
                    head_sha: head_sha.clone(),
                });
                Read {
                    observed: Observed::Branch(head),
                    found,
                }
            }
            Operation::PrOpen { .. } => match github.find_pull_request(token, branch).await? {
                Some(info) => Read {
                    observed: observed_pull(&info),
                    found: Some(WriteResult::Opened(info)),
                },
                None => Read {
                    observed: Observed::Pull(None),
                    found: None,
                },
            },
            Operation::PrUpdate { number, .. } => {
                let info = github.pull_request(token, *number).await?;
                Read {
                    observed: observed_pull(&info),
                    found: Some(WriteResult::Updated(info)),
                }
            }
            Operation::CiStart { head_sha, .. } => {
                let key = ci_input(call.run_id, &call.node_key, call.iteration, head_sha);
                let title = format!("olympus {key}");
                let run = github
                    .workflow_runs(token, head_sha)
                    .await?
                    .into_iter()
                    .filter(|run| run.display_title == title)
                    .map(|run| run.run_id)
                    .min();
                Read {
                    observed: Observed::Run(run),
                    found: run.map(|run| WriteResult::CiStarted {
                        operation_key: key,
                        workflow_run_id: Some(run),
                    }),
                }
            }
        };
        Ok(read)
    }

    /// Exactly one write with the token.
    pub(super) async fn write(
        &self,
        token: &InstallationToken,
        call: &ToolCall,
        prepared: &Prepared,
    ) -> Result<WriteResult, WriteError> {
        let request = &call.request;
        let github = &self.ports.github;
        match &request.operation {
            Operation::GitPush { head_sha } => {
                let push = BranchPush {
                    mirror_dir: &prepared.mirror_dir,
                    branch: &request.branch,
                    head_sha,
                };
                self.ports
                    .remote
                    .push(token, &push)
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
                    .create_pull_request(token, &new)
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
                    .update_pull_request(token, *number, &patch)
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
                    .dispatch_workflow(token, workflow, &request.branch, &inputs)
                    .await
                    .map_err(written)?;
                Ok(WriteResult::CiStarted {
                    operation_key: key,
                    workflow_run_id,
                })
            }
        }
    }

    /// From a prepared call to its end: joins or reserves the key, reads before it writes.
    pub(super) async fn reserve_and_send(
        &self,
        call: &ToolCall,
        prepared: &Prepared,
    ) -> Result<Done, ToolError> {
        let ledger = &self.ports.ledger;
        match ledger.join(&self.actor, call).await? {
            Reservation::Settled(end) => return Ok(Done::settled(end)),
            Reservation::Held => return Ok(Done::open(call, IN_PROGRESS)),
            Reservation::Absent | Reservation::Fresh(_) => {}
        }
        let token = match self.token(call).await {
            Ok(token) => token,
            Err(error) => return self.fail_unreserved(call, error.label()).await,
        };
        let read = match self.read_target(&token, call).await {
            Ok(read) => read,
            Err(error) => return self.fail_unreserved(call, error.label()).await,
        };
        let operation = &call.request.operation;
        let expected = expected_revision(operation, &read.observed);
        let record = match ledger.reserve(&self.actor, call, &expected).await? {
            Reservation::Fresh(record) => record,
            Reservation::Settled(end) => return Ok(Done::settled(end)),
            Reservation::Held | Reservation::Absent => return Ok(Done::open(call, IN_PROGRESS)),
        };
        match (judge(operation, &expected, 0, &read.observed), read.found) {
            (Judgement::Applied, Some(result)) => {
                ledger
                    .complete(&self.actor, call, &result, &prepared.flagged)
                    .await?;
                Ok(Done::confirmed(call, &result))
            }
            (Judgement::Blocked(reason), _) => {
                let held = ledger.block(&self.actor, call, &record, reason).await?;
                Ok(Done::blocked(call, reason.as_str(), held))
            }
            // `Applied` always comes with what was found.
            _ => self.send(&token, call, prepared, &record).await,
        }
    }

    async fn fail_unreserved(
        &self,
        call: &ToolCall,
        reason: &'static str,
    ) -> Result<Done, ToolError> {
        self.ports.ledger.fail(&self.actor, call, reason).await?;
        Ok(Done::failed(call, reason))
    }

    /// Counts the send, makes the one write and records its outcome.
    pub(super) async fn send(
        &self,
        token: &InstallationToken,
        call: &ToolCall,
        prepared: &Prepared,
        record: &OperationRecord,
    ) -> Result<Done, ToolError> {
        let ledger = &self.ports.ledger;
        let record = match ledger.mark_dispatched(&self.actor, call, record).await? {
            DispatchGate::Go(record) => record,
            DispatchGate::Denied(denied) => {
                let end = CallEnd::Denied {
                    id: call.id,
                    denied,
                };
                return Ok(Done::new(end, Tally::Failed));
            }
            DispatchGate::Blocked(reason) => {
                return Ok(Done::blocked(call, reason.as_str(), true));
            }
            DispatchGate::Taken => return Ok(Done::open(call, IN_PROGRESS)),
        };
        let mut done = match self.write(token, call, prepared).await {
            Ok(result) => {
                ledger
                    .complete(&self.actor, call, &result, &prepared.flagged)
                    .await?;
                Done::confirmed(call, &result)
            }
            Err(WriteError::NotSent(error) | WriteError::Refused(error))
                if record.dispatch_count <= 1 =>
            {
                let reason = error.label();
                if ledger.refused(&self.actor, call, &record, reason).await? {
                    Done::failed(call, reason)
                } else {
                    Done::open(call, IN_PROGRESS)
                }
            }
            // After a second send the first one may still have arrived, so the target is read
            // again.
            Err(
                WriteError::NotSent(error)
                | WriteError::Refused(error)
                | WriteError::Unknown(error),
            ) => {
                let reason = error.label();
                tracing::warn!(call = %call.id, reason, "the outcome of a tool call is unknown");
                ledger.mark_uncertain(call, &record).await?;
                Done::open(call, reason)
            }
        };
        done.sent = true;
        Ok(done)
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
