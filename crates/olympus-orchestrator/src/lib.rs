pub mod delivery;
pub mod dispatch;
pub mod executor;
pub mod maintenance;
pub mod observe;
pub mod queue;
pub mod release;
pub mod scheduler;
pub mod task_intake;
pub mod wiring;
pub mod worker;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use olympus_platform::config::OrchestratorSettings;

use dispatch::StepExecutor;
use worker::{WorkerPorts, WorkerSettings};

pub use wiring::OrchestratorError;

/// Runs the worker until `shutdown` resolves. Binds no socket.
/// Without `worker` it wakes every `tick_ms` and does nothing.
pub async fn run(
    settings: OrchestratorSettings,
    worker: Option<(WorkerPorts, Arc<dyn StepExecutor>, WorkerSettings)>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), OrchestratorError> {
    if let Some((ports, executor, worker_settings)) = worker {
        return worker::run(ports, executor, worker_settings, shutdown).await;
    }
    tokio::pin!(shutdown);
    let mut ticker = tokio::time::interval(Duration::from_millis(settings.tick_ms));
    loop {
        tokio::select! {
            _ = &mut shutdown => {
                tracing::info!("shutdown requested, stopping the orchestrator loop");
                return Ok(());
            }
            _ = ticker.tick() => {}
        }
    }
}
