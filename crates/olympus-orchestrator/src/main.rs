use std::convert::Infallible;
use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use olympus_app::maintenance::Maintenance;
use olympus_orchestrator::{
    OrchestratorError,
    dispatch::StepExecutor,
    executor,
    maintenance::{self, MaintenanceSettings},
    observe,
    release::{Release, ReleaseConfigError},
    run, wiring,
    worker::{WorkerPorts, WorkerSettings},
};
use olympus_platform::clock::SystemClock;
use olympus_platform::config::OrchestratorSettings;
use olympus_platform::{shutdown, telemetry, telemetry::ops_metrics::OpsMetrics};
use serde_json::json;

const SERVICE: &str = "olympus-orchestrator";
/// `EX_CONFIG` of sysexits.
const CONFIG_EXIT: u8 = 78;

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

type Worker = (WorkerPorts, Arc<dyn StepExecutor>, WorkerSettings);

type Upkeep = (Arc<dyn Maintenance>, MaintenanceSettings);

/// Names the variable that stops the start, never its value.
fn refuse(error: ReleaseConfigError) -> ExitCode {
    let (reason, name) = match error {
        ReleaseConfigError::Missing(name) => ("missing_config", name),
        ReleaseConfigError::Invalid(name) => ("invalid_config", name),
        ReleaseConfigError::InvalidValue(name) => ("invalid_value", name),
    };
    let line = json!({"event": "startup_failed", "reason": reason, "name": name});
    // Nothing is left to do when stderr is gone.
    let _ = writeln!(std::io::stderr(), "{line}");
    ExitCode::from(CONFIG_EXIT)
}

/// The worker of this process and its maintenance, or `None` without a database.
fn worker(
    settings: &OrchestratorSettings,
    release: Option<Release>,
    observation: Option<&mut observe::Observation>,
) -> Result<Option<(Worker, Upkeep)>, OrchestratorError> {
    let Some((ports, port)) = wiring::build_observing(&env_lookup, observation)? else {
        return Ok(None);
    };
    let worker_settings = WorkerSettings::from_lookup(&env_lookup, settings.tick_ms)?;
    let mut executor = executor::from_lookup(&env_lookup)?;
    if let Some(release) = release {
        executor = release.wrap(executor);
    }
    let upkeep = MaintenanceSettings::from_lookup(&env_lookup, worker_settings.worker_id.clone())?;
    Ok(Some(((ports, executor, worker_settings), (port, upkeep))))
}

/// Observes confirmed rollouts, or waits for ever without a database.
async fn observe_releases(observation: Option<observe::Observation>) -> Infallible {
    match observation {
        Some(observation) => observe::run(observation).await,
        None => std::future::pending().await,
    }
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

    let release = match wiring::release(&env_lookup) {
        Ok(release) => release,
        Err(error) => return refuse(error),
    };
    let mut observation = match wiring::observation(&env_lookup) {
        Ok(observation) => observation,
        Err(error) => return refuse(error),
    };

    // Register the signal handlers before announcing the process (see olympus-api).
    let stop = shutdown::signal();
    println!("{}", json!({"event": "started", "service": SERVICE}));

    let result = match worker(&settings, release, observation.as_mut()) {
        // Maintenance ends when the worker returns.
        Ok(Some((worker, (port, upkeep)))) => tokio::select! {
            result = run(settings, Some(worker), stop) => result,
            never = maintenance::run(port, Arc::new(SystemClock), upkeep, OpsMetrics::global()) => {
                match never {}
            }
            never = observe_releases(observation) => match never {},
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
