use std::time::Duration;

use olympus_core::clock::SharedClock;
use olympus_core::storage::claims::{self, Claim, ClaimConfig, ClaimError, ClaimRef};
use sqlx::PgPool;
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
    pub pool: PgPool,
    pub clock: SharedClock,
    pub worker_id: String,
    pub cfg: ClaimConfig,
}

impl QueueWorker {
    pub async fn poll_once(&self) -> Result<Option<Claim>, ClaimError> {
        claims::claim_next(&self.pool, self.clock.as_ref(), &self.worker_id, &self.cfg).await
    }

    // reason: heartbeat task owned by LeaseGuard; moves with T12
    #[allow(clippy::disallowed_methods)]
    pub fn start_heartbeat(&self, claim: &Claim) -> LeaseGuard {
        let pool = self.pool.clone();
        let clock = self.clock.clone();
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
                match claims::heartbeat(&pool, clock.as_ref(), &claim, &cfg).await {
                    Err(ClaimError::Stale { .. } | ClaimError::LeaseExpired) => {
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
