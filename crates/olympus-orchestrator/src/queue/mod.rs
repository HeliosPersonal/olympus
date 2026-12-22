use std::sync::Arc;
use std::time::Duration;

use olympus_app::execution::{Claim, ExecutionError, WorkQueue};
use olympus_domain::storage::claims::{ClaimConfig, ClaimRef};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub fn new_worker_id() -> String {
    format!(
        "{}:{}:{}",
        gethostname::gethostname().to_string_lossy(),
        std::process::id(),
        uuid::Uuid::now_v7()
    )
}

pub struct QueueWorker {
    pub queue: Arc<dyn WorkQueue>,
    pub worker_id: String,
    pub cfg: ClaimConfig,
}

impl QueueWorker {
    pub async fn poll_once(&self) -> Result<Option<Claim>, ExecutionError> {
        self.queue.claim_next(&self.worker_id, &self.cfg).await
    }

    // reason: heartbeat task owned by LeaseGuard
    #[allow(clippy::disallowed_methods)]
    pub fn start_heartbeat(&self, claim: &Claim) -> LeaseGuard {
        let queue = self.queue.clone();
        let cfg = self.cfg.clone();
        let claim = ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        };
        let lost = CancellationToken::new();
        let signal = lost.clone();
        // reason: LeaseGuard aborts the heartbeat task on drop.
        let task = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(cfg.heartbeat_ms as u64));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                match queue.heartbeat(&claim, &cfg).await {
                    Err(ExecutionError::Stale(_) | ExecutionError::LeaseExpired(_)) => {
                        signal.cancel();
                        break;
                    }
                    Err(error) => tracing::warn!(%error, "lease heartbeat failed"),
                    Ok(_) => {}
                }
            }
        });
        LeaseGuard { task, lost }
    }
}

pub struct LeaseGuard {
    task: JoinHandle<()>,
    lost: CancellationToken,
}

impl LeaseGuard {
    pub fn lost(&self) -> CancellationToken {
        self.lost.clone()
    }
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        self.task.abort();
    }
}
