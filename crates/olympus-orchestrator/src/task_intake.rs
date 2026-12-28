//! The analysis worker of free-text task intake (AC-16). The production binary does not start it.

use std::{future::Future, sync::Arc, time::Duration};

use olympus_app::tasks::{JobAttempt, TaskAnalyst, TaskError, TaskIntakeStore};
use olympus_domain::tasks::{AnalystOutput, FailureCode};

/// How long one analysis may take. It is shorter than the lease of a claimed job.
const DEADLINE: Duration = Duration::from_secs(60);

/// What one pass over the queue did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOnce {
    Idle,
    Completed(JobAttempt),
    Failed(FailureCode),
}

/// Parses the raw answer of an analyst adapter. Unknown keys are refused.
pub fn parse_analyst_output(raw: &str) -> Result<AnalystOutput, FailureCode> {
    serde_json::from_str(raw).map_err(|_| FailureCode::InvalidOutput)
}

pub struct TaskIntakeWorker {
    store: Arc<dyn TaskIntakeStore>,
    analyst: Arc<dyn TaskAnalyst>,
    deadline: Duration,
}

impl TaskIntakeWorker {
    pub fn new(store: Arc<dyn TaskIntakeStore>, analyst: Arc<dyn TaskAnalyst>) -> Self {
        Self {
            store,
            analyst,
            deadline: DEADLINE,
        }
    }

    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Expires old leases, then analyses the oldest queued job.
    pub async fn run_once(&self) -> Result<RunOnce, TaskError> {
        self.store.expire_leases().await?;
        let Some(claim) = self.store.claim_next().await? else {
            return Ok(RunOnce::Idle);
        };
        let (scope, attempt, lease) = (claim.scope, claim.attempt, claim.lease);
        let answer = tokio::time::timeout(self.deadline, self.analyst.analyze(claim.input))
            .await
            .unwrap_or(Err(FailureCode::Timeout));
        let code = match answer {
            Ok(output) => match self.store.complete(scope, attempt, lease, output).await {
                Ok(()) => return Ok(RunOnce::Completed(attempt)),
                Err(TaskError::Validation(_)) => FailureCode::InvalidOutput,
                Err(error) => return Err(error),
            },
            Err(code) => code,
        };
        self.store.fail(scope, attempt, lease, code).await?;
        Ok(RunOnce::Failed(code))
    }

    /// Works through the queue until `shutdown` resolves, sleeping `poll` when there is
    /// nothing to do. A job cut off by the shutdown fails when its lease expires.
    pub async fn run(&self, poll: Duration, shutdown: impl Future<Output = ()>) {
        let work = async {
            loop {
                match self.run_once().await {
                    Ok(RunOnce::Idle) => tokio::time::sleep(poll).await,
                    Ok(_) => {}
                    Err(error) => {
                        tracing::warn!(%error, "task intake pass failed");
                        tokio::time::sleep(poll).await;
                    }
                }
            }
        };
        tokio::select! {
            _ = shutdown => {}
            () = work => {}
        }
    }
}
