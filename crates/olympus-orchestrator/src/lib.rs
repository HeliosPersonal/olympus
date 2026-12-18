pub mod dispatch;
pub mod queue;

use std::future::Future;
use std::time::Duration;

use olympus_core::config::OrchestratorSettings;

#[derive(thiserror::Error, Debug)]
pub enum OrchestratorError {
    #[error("orchestrator I/O failed: {0}")]
    Io(std::io::Error),
}

/// Runs the idle loop: wakes every `tick_ms` until `shutdown` resolves. Binds no socket.
pub async fn run(
    settings: OrchestratorSettings,
    shutdown: impl Future<Output = ()>,
) -> Result<(), OrchestratorError> {
    tokio::pin!(shutdown);
    let mut ticker = tokio::time::interval(Duration::from_millis(settings.tick_ms));
    loop {
        tokio::select! {
            _ = &mut shutdown => {
                tracing::info!("shutdown requested, stopping the orchestrator loop");
                return Ok(());
            }
            _ = ticker.tick() => {
                tracing::debug!("orchestrator tick");
            }
        }
    }
}
