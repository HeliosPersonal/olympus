use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use olympus_app::{maintenance::Maintenance, release::observe::ObservationSource};
use olympus_orchestrator::{
    OrchestratorError,
    dispatch::StepExecutor,
    executor,
    maintenance::{self, MaintenanceSettings},
    observe::{self, Observation},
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
    source: Option<Arc<dyn ObservationSource>>,
) -> Result<Option<(Worker, Upkeep, Observation)>, OrchestratorError> {
    let Some(((ports, port), observation)) = wiring::build_observing(&env_lookup, source)? else {
        return Ok(None);
    };
    let worker_settings = WorkerSettings::from_lookup(&env_lookup, settings.tick_ms)?;
    let mut executor = executor::from_lookup(&env_lookup)?;
    if let Some(release) = release {
        executor = release.wrap(executor);
    }
    let upkeep = MaintenanceSettings::from_lookup(&env_lookup, worker_settings.worker_id.clone())?;
    let worker = (ports, executor, worker_settings);
    Ok(Some((worker, (port, upkeep), observation)))
}

#[tokio::main]
// reason: The startup line is part of the process contract.
#[allow(clippy::print_stdout)]
async fn main() -> ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-delivery-gate"))
    {
        let mode = if cfg!(feature = "delivery-fixture-dispatch") {
            "fixture_only"
        } else {
            "production_closed"
        };
        println!("{}", json!({"event": "delivery_gate", "mode": mode}));
        return ExitCode::SUCCESS;
    }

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
    let source = match wiring::observation_source(&env_lookup) {
        Ok(source) => source,
        Err(error) => return refuse(error),
    };

    // Register the signal handlers before announcing the process (see olympus-api).
    let stop = shutdown::signal();
    println!("{}", json!({"event": "started", "service": SERVICE}));

    let result = match worker(&settings, release, source) {
        // Maintenance ends when the worker returns.
        Ok(Some((worker, (port, upkeep), observation))) => tokio::select! {
            result = run(settings, Some(worker), stop) => result,
            never = maintenance::run(port, Arc::new(SystemClock), upkeep, OpsMetrics::global()) => {
                match never {}
            }
            never = observe::run(observation) => match never {},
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
