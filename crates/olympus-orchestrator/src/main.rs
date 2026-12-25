use std::process::ExitCode;
use std::sync::Arc;

use olympus_app::maintenance::Maintenance;
use olympus_orchestrator::{
    OrchestratorError,
    dispatch::StepExecutor,
    executor,
    maintenance::{self, MaintenanceSettings},
    run, wiring,
    worker::{WorkerPorts, WorkerSettings},
};
use olympus_platform::clock::SystemClock;
use olympus_platform::config::OrchestratorSettings;
use olympus_platform::{shutdown, telemetry, telemetry::ops_metrics::OpsMetrics};
use serde_json::json;

const SERVICE: &str = "olympus-orchestrator";

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

type Worker = (WorkerPorts, Arc<dyn StepExecutor>, WorkerSettings);

type Upkeep = (Arc<dyn Maintenance>, MaintenanceSettings);

/// The worker of this process and its maintenance, or `None` without a database.
fn worker(settings: &OrchestratorSettings) -> Result<Option<(Worker, Upkeep)>, OrchestratorError> {
    let Some((ports, port)) = wiring::build(&env_lookup)? else {
        return Ok(None);
    };
    let worker_settings = WorkerSettings::from_lookup(&env_lookup, settings.tick_ms)?;
    let executor = executor::from_lookup(&env_lookup)?;
    let upkeep = MaintenanceSettings::from_lookup(&env_lookup, worker_settings.worker_id.clone())?;
    Ok(Some(((ports, executor, worker_settings), (port, upkeep))))
}

#[tokio::main]
// reason: The startup line is part of the process contract.
#[allow(clippy::print_stdout)]
async fn main() -> ExitCode {
    let _telemetry = telemetry::init_tracing(SERVICE);

    let settings = match OrchestratorSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            tracing::error!(error = %err, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };

    // Register the signal handlers before announcing the process (see olympus-api).
    let stop = shutdown::signal();
    println!("{}", json!({"event": "started", "service": SERVICE}));

    let result = match worker(&settings) {
        // Maintenance ends when the worker returns.
        Ok(Some((worker, (port, upkeep)))) => tokio::select! {
            result = run(settings, Some(worker), stop) => result,
            never = maintenance::run(port, Arc::new(SystemClock), upkeep, OpsMetrics::global()) => {
                match never {}
            }
        },
        Ok(None) => run(settings, None, stop).await,
        Err(err) => Err(err),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "orchestrator failed");
            ExitCode::FAILURE
        }
    }
}
