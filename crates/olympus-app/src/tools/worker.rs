//! The loop that performs accepted calls and repairs, on a schedule, what was lost.

use std::{future::ready, time::Duration};

use tokio::{
    sync::watch,
    time::{MissedTickBehavior, interval, sleep},
};

use super::{
    execute::{ToolError, ToolExecutor},
    reconcile::PullRequestReconciler,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolWorkerSettings {
    /// The wait when there is no accepted call.
    pub idle: Duration,
    /// How often recovery and the reading of pull requests run.
    pub maintenance_every: Duration,
    /// The most that one maintenance run takes of each.
    pub batch: usize,
}

impl Default for ToolWorkerSettings {
    fn default() -> Self {
        Self {
            idle: Duration::from_millis(250),
            maintenance_every: Duration::from_secs(10),
            batch: 50,
        }
    }
}

/// Spawns nothing: its owner awaits [`ToolWorker::run`].
pub struct ToolWorker {
    executor: ToolExecutor,
    reconciler: PullRequestReconciler,
    settings: ToolWorkerSettings,
}

impl ToolWorker {
    pub fn new(
        executor: ToolExecutor,
        reconciler: PullRequestReconciler,
        settings: ToolWorkerSettings,
    ) -> Self {
        Self {
            executor,
            reconciler,
            settings,
        }
    }

    /// Returns when `stop` holds `true` or its sender is gone, after the step in progress.
    pub async fn run(&self, mut stop: watch::Receiver<bool>) {
        // A period of zero is not allowed.
        let every = self
            .settings
            .maintenance_every
            .max(Duration::from_millis(1));
        let mut maintenance = interval(every);
        maintenance.set_missed_tick_behavior(MissedTickBehavior::Delay);
        while !stopped(&stop) {
            // Checked between calls, so that a stream of calls does not starve it.
            let due = tokio::select! {
                biased;
                _ = maintenance.tick() => true,
                () = ready(()) => false,
            };
            if due {
                self.maintain().await;
                if stopped(&stop) {
                    break;
                }
            }
            let idle = match self.executor.execute_next().await {
                Ok(end) => end.is_none(),
                Err(error) => {
                    log(&error);
                    true
                }
            };
            if idle {
                tokio::select! {
                    () = sleep(self.settings.idle) => {}
                    // A dropped sender ends the wait too.
                    _ = stop.changed() => {}
                }
            }
        }
    }

    async fn maintain(&self) {
        if let Err(error) = self.executor.recover(self.settings.batch).await {
            log(&error);
        }
        let batch = i64::try_from(self.settings.batch).unwrap_or(i64::MAX);
        if self.reconciler.pass(batch).await.is_err() {
            tracing::error!(kind = "ledger", "the pull requests were not reconciled");
        }
    }
}

fn stopped(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow() || stop.has_changed().is_err()
}

/// The kind only, because an error can quote a program or a provider.
fn log(error: &ToolError) {
    let kind = match error {
        ToolError::Prepare(_) => "prepare",
        ToolError::Ledger(_) => "ledger",
    };
    tracing::error!(kind, "a step of the tool worker failed");
}
