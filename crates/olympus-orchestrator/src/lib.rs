pub mod dispatch;
pub mod queue;
pub mod scheduler;
pub mod wiring;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use olympus_app::{
    capacity::{Instance, InstanceRegistry},
    execution::{Housekeeping, WorkQueue},
};
use olympus_platform::config::OrchestratorSettings;

pub use wiring::OrchestratorError;

/// Runs the idle loop: wakes every `tick_ms` until `shutdown` resolves. Binds no socket.
/// Without `execution` the ticks do nothing.
pub async fn run<E: WorkQueue + Housekeeping>(
    settings: OrchestratorSettings,
    execution: Option<(Arc<E>, Arc<dyn InstanceRegistry>)>,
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
                if let Some((execution, instances)) = &execution {
                    let instance = Instance {
                        worker_id: worker_id.clone(),
                        current_semantics: olympus_domain::workflow::semantics::CURRENT.0,
                        supported_semantics: claim_cfg.supported_semantics.clone(),
                    };
                    if let Err(error) = instances.heartbeat(&instance).await {
                        tracing::warn!(%error, "orchestrator heartbeat failed");
                    } else if let Err(error) = scheduler::tick(execution.as_ref(), execution.as_ref(), instances.as_ref(), &worker_id, &claim_cfg).await {
                        tracing::warn!(%error, "orchestrator tick failed");
                    }
                }
            }
        }
    }
}
