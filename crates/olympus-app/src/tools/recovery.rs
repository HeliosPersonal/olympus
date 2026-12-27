//! Resolves writes whose executor stopped or did not learn the outcome: the target is read
//! before anything is sent again.

use olympus_domain::tools::{BlockReason, Judgement, Operation, judge};

use super::{
    dispatch::{Done, IN_PROGRESS, Tally},
    execute::{ToolError, ToolExecutor},
    operations::{Due, OperationRecord, UnreadableRow},
    ports::{ToolCall, WriteResult},
    prepare::PrepareError,
};

/// The reason of a call that `prepare` kept failing for.
const PREPARE_FAILED: &str = "prepare_failed";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoverReport {
    /// Each examined row counts in one of `confirmed`, `blocked`, `open`, `failed` and
    /// `errors`.
    pub examined: usize,
    pub confirmed: usize,
    /// Writes made by this pass.
    pub sent: usize,
    pub blocked: usize,
    /// Still `performing`.
    pub open: usize,
    pub failed: usize,
    /// Rows that could not be read or handled. Each is deferred.
    pub errors: u32,
}

impl RecoverReport {
    fn count(&mut self, done: &Done) {
        match done.tally {
            Tally::Confirmed => self.confirmed += 1,
            Tally::Blocked => self.blocked += 1,
            Tally::Failed => self.failed += 1,
            Tally::Open => self.open += 1,
        }
        self.sent += usize::from(done.sent);
    }
}

impl ToolExecutor {
    /// Handles at most `limit` due operations and abandoned calls. One row that fails does
    /// not stop the pass. An error before a row is known ends it.
    pub async fn recover(&self, limit: usize) -> Result<RecoverReport, ToolError> {
        let mut report = RecoverReport::default();
        while report.examined < limit {
            let outcome = match self.ports.ledger.take_due(&self.actor).await {
                Ok(Some(due)) => self.handle(&due).await,
                Ok(None) => break,
                Err(error) if error.0.is::<UnreadableRow>() => Err(ToolError::Ledger(error)),
                Err(error) => return Err(error.into()),
            };
            report.examined += 1;
            match outcome {
                Ok(done) => report.count(&done),
                Err(error) => {
                    report.errors += 1;
                    // The kind only, because an error can quote a program or a provider.
                    let kind = error.kind();
                    tracing::error!(kind, "a due row was not recovered");
                }
            }
        }
        Ok(report)
    }

    async fn handle(&self, due: &Due) -> Result<Done, ToolError> {
        match &due.operation {
            Some(record) => self.resolve(due, record).await,
            None => self.restart(due).await,
        }
    }

    /// A call that stopped before its reservation takes the whole path again.
    async fn restart(&self, due: &Due) -> Result<Done, ToolError> {
        let call = &due.call;
        match self.prepare(call).await {
            Ok(prepared) => self.reserve_and_send(call, &prepared).await,
            Err(PrepareError::Denied(denied)) => {
                self.ports.ledger.deny(&self.actor, call, &denied).await?;
                Ok(Done::failed(call, denied.label()))
            }
            Err(error) if !due.expired => Err(ToolError::Prepare(error)),
            Err(_) => {
                tracing::warn!(call = %call.id, "a call could not be prepared and is ended");
                self.ports
                    .ledger
                    .fail(&self.actor, call, PREPARE_FAILED)
                    .await?;
                Ok(Done::failed(call, PREPARE_FAILED))
            }
        }
    }

    /// Reads the target of an open operation and confirms, blocks or sends.
    async fn resolve(&self, due: &Due, record: &OperationRecord) -> Result<Done, ToolError> {
        let call = &due.call;
        let ledger = &self.ports.ledger;
        let read = match self.token(call).await {
            Ok(token) => self
                .read_target(&token, call)
                .await
                .map(|read| (token, read)),
            Err(error) => Err(error),
        };
        let (token, read) = match read {
            Ok(read) => read,
            Err(error) => {
                let reason = error.label();
                tracing::warn!(call = %call.id, reason, "the target of a write is not readable");
                // A target that was never readable can never confirm the write.
                if due.expired {
                    return self.end(due, record).await;
                }
                ledger.mark_unreadable(&self.actor, call, record).await?;
                return Ok(Done::open(call, reason));
            }
        };
        let judgement = judge(
            &call.request.operation,
            &record.expected_revision,
            record.dispatch_count,
            &read.observed,
        );
        match (judgement, read.found) {
            (Judgement::Applied, Some(result)) => self.confirm(due, record, &result).await,
            (Judgement::Blocked(reason), _) => {
                let held = ledger.block(&self.actor, call, record, reason).await?;
                Ok(Done::blocked(call, reason.as_str(), held))
            }
            _ => {
                let prepared = match self.prepare(call).await {
                    Ok(prepared) => prepared,
                    Err(PrepareError::Denied(denied)) => {
                        ledger.deny(&self.actor, call, &denied).await?;
                        return Ok(denial_tally(
                            due,
                            record,
                            Done::failed(call, denied.label()),
                        ));
                    }
                    Err(error) => return self.give_up(due, record, error).await,
                };
                let done = self.send(&token, call, &prepared, record).await?;
                Ok(denial_tally(due, record, done))
            }
        }
    }

    /// Records an applied write. A push gets the protected paths it changed.
    async fn confirm(
        &self,
        due: &Due,
        record: &OperationRecord,
        result: &WriteResult,
    ) -> Result<Done, ToolError> {
        let call = &due.call;
        let flagged = match &call.request.operation {
            Operation::GitPush { head_sha } => match self.pushed_flags(call, head_sha).await {
                Ok(flagged) => flagged,
                Err(error) => return self.give_up(due, record, error).await,
            },
            _ => Vec::new(),
        };
        self.ports
            .ledger
            .complete(&self.actor, call, result, &flagged)
            .await?;
        Ok(Done::confirmed(call, result))
    }

    /// An error of `prepare` is retried while the call is young. Then the operation ends.
    async fn give_up(
        &self,
        due: &Due,
        record: &OperationRecord,
        error: PrepareError,
    ) -> Result<Done, ToolError> {
        if !due.expired {
            return Err(ToolError::Prepare(error));
        }
        tracing::warn!(call = %due.call.id, "a call could not be prepared and is ended");
        self.end(due, record).await
    }

    /// Releases the key when nothing was sent, else blocks it. Writes nothing to the target.
    async fn end(&self, due: &Due, record: &OperationRecord) -> Result<Done, ToolError> {
        let call: &ToolCall = &due.call;
        let ledger = &self.ports.ledger;
        if record.dispatch_count == 0 {
            let held = ledger
                .refused(&self.actor, call, record, PREPARE_FAILED)
                .await?;
            return Ok(if held {
                Done::failed(call, PREPARE_FAILED)
            } else {
                Done::open(call, IN_PROGRESS)
            });
        }
        let reason = BlockReason::ReconcileUnverifiable;
        let held = ledger.block(&self.actor, call, record, reason).await?;
        Ok(Done::blocked(call, reason.as_str(), held))
    }
}

/// A denial of the last call of a sent operation blocks it.
fn denial_tally(due: &Due, record: &OperationRecord, mut done: Done) -> Done {
    let denied = done.tally == Tally::Failed && !done.sent;
    if denied && due.last_call && record.dispatch_count > 0 {
        done.tally = Tally::Blocked;
    }
    done
}
