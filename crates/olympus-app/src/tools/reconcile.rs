//! Reads the pull requests that are due, which repairs missed webhooks.

use std::sync::Arc;

use chrono::TimeDelta;
use olympus_domain::{
    clock::SharedClock,
    tools::{Permissions, PullRequestStatus, aggregate_checks, aggregate_reviews},
};

use super::{
    github::{GithubApi, GithubError},
    ports::{DuePullRequest, PullRequestRecords, ToolLedgerError},
};

pub const RECONCILE_EVERY: TimeDelta = TimeDelta::seconds(300);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    pub checked: usize,
    pub changed: usize,
    pub failures: usize,
}

pub struct PullRequestReconciler {
    records: Arc<dyn PullRequestRecords>,
    github: Arc<dyn GithubApi>,
    clock: SharedClock,
    every: TimeDelta,
}

impl PullRequestReconciler {
    pub fn new(
        records: Arc<dyn PullRequestRecords>,
        github: Arc<dyn GithubApi>,
        clock: SharedClock,
        every: TimeDelta,
    ) -> Self {
        Self {
            records,
            github,
            clock,
            every,
        }
    }

    /// Reads at most `limit` due pull requests. A failed read postpones its row. A row that
    /// was written during its read is not written here and stays due.
    pub async fn pass(&self, limit: i64) -> Result<ReconcileReport, ToolLedgerError> {
        let mut report = ReconcileReport::default();
        for due in self.records.due(limit).await? {
            report.checked += 1;
            let read = self.read(&due).await;
            let next = self.clock.now() + self.every;
            match read {
                Ok(status) => {
                    let changed = self
                        .records
                        .store(due.id, due.revision, &status, next)
                        .await?;
                    report.changed += usize::from(changed);
                }
                Err(error) => {
                    tracing::warn!(
                        pull_request = %due.id,
                        reason = error.label(),
                        "a pull request could not be read"
                    );
                    // A row that a newer write took over is left as that write made it.
                    let postponed = self.records.postpone(due.id, due.revision, next).await?;
                    report.failures += usize::from(postponed);
                }
            }
        }
        Ok(report)
    }

    async fn read(&self, due: &DuePullRequest) -> Result<PullRequestStatus, GithubError> {
        let permissions = Permissions::from([("checks", "read"), ("pull_requests", "read")]);
        let github = &self.github;
        let token = github
            .installation_token(&due.repository, &permissions)
            .await?;
        let info = github.pull_request(&token, due.number).await?;
        let checks = github.check_runs(&token, &info.head_sha).await?;
        let reviews = github.reviews(&token, due.number).await?;
        Ok(PullRequestStatus {
            head_sha: info.head_sha,
            base_ref: info.base_ref,
            state: info.state,
            check_state: aggregate_checks(&checks),
            review_state: aggregate_reviews(&reviews),
            provider_updated_at: info.updated_at,
        })
    }
}
