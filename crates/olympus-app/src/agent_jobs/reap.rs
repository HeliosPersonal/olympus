//! Removes Jobs without a live attempt and worktrees of ended runs.

use std::{fmt::Display, sync::Arc};

use chrono::TimeDelta;
use olympus_domain::{agent_jobs::AttemptOutcome, clock::SharedClock, domain::actor::Actor};

use super::ports::{JobCluster, JobLedger, JobRow};
use crate::worktrees::{ports::WorktreeRepository, roles::RoleWorktrees};

/// How long the worktrees of an ended run stay.
const WORKTREE_TIME: TimeDelta = TimeDelta::hours(1);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReapReport {
    pub jobs_deleted: usize,
    /// Rows of ended attempts whose Job is gone.
    pub jobs_closed: usize,
    pub worktrees_removed: usize,
    pub failures: usize,
}

impl ReapReport {
    /// The value, or `None` after counting and logging the failure.
    fn note<T, E: Display>(&mut self, step: &'static str, result: Result<T, E>) -> Option<T> {
        result
            .inspect_err(|error| {
                self.failures += 1;
                tracing::warn!(step, %error, "reaper call failed");
            })
            .ok()
    }
}

struct Worktrees {
    roles: Arc<RoleWorktrees>,
    git: Arc<dyn WorktreeRepository>,
}

pub struct JobReaper {
    ledger: Arc<dyn JobLedger>,
    cluster: Arc<dyn JobCluster>,
    clock: SharedClock,
    actor: Actor,
    worktrees: Option<Worktrees>,
}

impl JobReaper {
    pub fn new(
        ledger: Arc<dyn JobLedger>,
        cluster: Arc<dyn JobCluster>,
        clock: SharedClock,
        actor: Actor,
    ) -> Self {
        Self {
            ledger,
            cluster,
            clock,
            actor,
            worktrees: None,
        }
    }

    pub fn with_worktrees(
        mut self,
        roles: Arc<RoleWorktrees>,
        git: Arc<dyn WorktreeRepository>,
    ) -> Self {
        self.worktrees = Some(Worktrees { roles, git });
        self
    }

    /// One pass over everything. A failed call is counted and does not stop the pass.
    pub async fn pass(&self) -> ReapReport {
        let mut report = ReapReport::default();
        let abandoned = report.note("abandoned", self.ledger.abandoned().await);
        for row in abandoned.unwrap_or_default() {
            self.close(&row, &mut report).await;
        }
        self.delete_unknown(&mut report).await;
        if let Some(worktrees) = &self.worktrees {
            self.remove_worktrees(worktrees, &mut report).await;
        }
        tracing::info!(
            jobs_deleted = report.jobs_deleted,
            jobs_closed = report.jobs_closed,
            worktrees_removed = report.worktrees_removed,
            failures = report.failures,
            "reaper pass"
        );
        report
    }

    async fn delete(&self, job_name: &str, report: &mut ReapReport) -> bool {
        let deleted = report.note("delete", self.cluster.delete(job_name).await);
        report.jobs_deleted += usize::from(deleted.is_some());
        deleted.is_some()
    }

    /// Closes the row once its Job is gone; until then the next pass comes back to it.
    async fn close(&self, row: &JobRow, report: &mut ReapReport) {
        if !self.delete(&row.job_name, report).await {
            return;
        }
        let observed = self.cluster.observe(&row.job_name).await;
        if let Some(None) = report.note("observe", observed) {
            let closed = self
                .ledger
                .finish(&self.actor, row.attempt_id, &AttemptOutcome::Deleted)
                .await;
            report.jobs_closed += usize::from(report.note("finish", closed).is_some());
        }
    }

    /// A row is written before its Job, so a Job without one belongs to nobody. Neither does a
    /// Job that appeared after its row was closed.
    async fn delete_unknown(&self, report: &mut ReapReport) {
        let Some(names) = report.note("job_names", self.cluster.job_names().await) else {
            return;
        };
        let unknown = report.note("unknown_jobs", self.ledger.unknown_jobs(&names).await);
        for name in unknown.unwrap_or_default() {
            self.delete(&name, report).await;
        }
    }

    async fn remove_worktrees(&self, worktrees: &Worktrees, report: &mut ReapReport) {
        let Some(runs) = report.note("run_ids", worktrees.git.run_ids().await) else {
            return;
        };
        let before = self.clock.now() - WORKTREE_TIME;
        let ended = report.note("ended_runs", self.ledger.ended_runs(&runs, before).await);
        for run in ended.unwrap_or_default() {
            let removed = report.note("reap_run", worktrees.roles.reap_run(run).await);
            report.worktrees_removed += removed.unwrap_or_default();
        }
    }
}
