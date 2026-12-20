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
// reason: sanctioned boundary until T18
#[allow(clippy::disallowed_methods)]
pub async fn run(
    settings: OrchestratorSettings,
    shutdown: impl Future<Output = ()>,
) -> Result<(), OrchestratorError> {
    tokio::pin!(shutdown);
    let db = match std::env::var("OLYMPUS_DATABASE_URL") {
        Ok(url) if !url.is_empty() => {
            let config = olympus_core::storage::settings::DbSettings::from_lookup(&|key| {
                std::env::var(key).ok()
            })
            .map_err(|error| OrchestratorError::Io(std::io::Error::other(error)))?;
            Some(
                olympus_core::storage::pool::connect_lazy(&config)
                    .map_err(|error| OrchestratorError::Io(std::io::Error::other(error)))?,
            )
        }
        _ => None,
    };
    let worker_id = queue::new_worker_id();
    let claim_cfg = olympus_core::storage::claims::ClaimConfig::default();
    let mut ticker = tokio::time::interval(Duration::from_millis(settings.tick_ms));
    loop {
        tokio::select! {
            _ = &mut shutdown => {
                tracing::info!("shutdown requested, stopping the orchestrator loop");
                return Ok(());
            }
            _ = ticker.tick() => {
                if let Some(pool) = &db
                    && let Err(error) = scheduler::tick(pool, &olympus_core::clock::SystemClock, &worker_id, &claim_cfg).await {
                    tracing::warn!(%error, "orchestrator tick failed");
                }
            }
        }
    }
}

pub mod scheduler;
