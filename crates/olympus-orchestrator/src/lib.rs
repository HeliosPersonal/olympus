pub mod dispatch;
pub mod queue;
pub mod scheduler;
pub mod wiring;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use olympus_app::execution::{Housekeeping, WorkQueue};
use olympus_platform::config::OrchestratorSettings;

pub use wiring::OrchestratorError;

/// Runs the idle loop: wakes every `tick_ms` until `shutdown` resolves. Binds no socket.
/// Without `execution` the ticks do nothing.
pub async fn run<E: WorkQueue + Housekeeping>(
    settings: OrchestratorSettings,
    execution: Option<Arc<E>>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), OrchestratorError> {
    tokio::pin!(shutdown);
    let worker_id = queue::new_worker_id();
    let claim_cfg = olympus_domain::storage::claims::ClaimConfig::default();
    let mut ticker = tokio::time::interval(Duration::from_millis(settings.tick_ms));
    loop {
        tokio::select! {
            _ = &mut shutdown => {
                tracing::info!("shutdown requested, stopping the orchestrator loop");
                return Ok(());
            }
            _ = ticker.tick() => {
                if let Some(execution) = &execution
                    && let Err(error) = scheduler::tick(execution.as_ref(), execution.as_ref(), &worker_id, &claim_cfg).await {
                    tracing::warn!(%error, "orchestrator tick failed");
                }
            }
        }
    }
}
