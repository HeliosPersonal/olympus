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

mod delivery_runtime;
mod mirror_refresh;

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
    delivery: Option<(
        Arc<dyn StepExecutor>,
        Arc<dyn olympus_app::delivery::ports::AgentLedger>,
    )>,
) -> Result<Option<(Worker, Upkeep, Observation)>, OrchestratorError> {
    let Some(((ports, port), observation)) = wiring::build_observing(&env_lookup, source)? else {
        return Ok(None);
    };
    let worker_settings = WorkerSettings::from_lookup(&env_lookup, settings.tick_ms)?;
    let fallback = executor::from_lookup(&env_lookup)?;
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let composed = delivery.is_some();
    let mut executor: Arc<dyn StepExecutor> = match delivery {
        Some((delivery, ledger)) => Arc::new(olympus_orchestrator::delivery::DeliveryRouter {
            ledger,
            delivery,
            fallback,
        }),
        None => fallback,
    };
    // The development fixture executor (already checked by `from_lookup`) creates no Job, so it
    // needs no gate unless delivery is composed.
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    if composed || env_lookup("OLYMPUS_ORCH_EXECUTOR").as_deref() != Some("fixture") {
        let db = olympus_postgres::storage::settings::DbSettings::from_lookup(&env_lookup)
            .map_err(OrchestratorError::Settings)?;
        let pool =
            olympus_postgres::storage::pool::connect_lazy(&db).map_err(OrchestratorError::Pool)?;
        executor = Arc::new(executor::CredentialGate {
            ledger: Arc::new(olympus_postgres::delivery::PgDeliveryLedger::new(
                pool,
                Arc::new(SystemClock),
            )),
            fallback: executor,
        });
    }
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
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--print-runtime-settings"))
    {
        println!(
            "{}",
            serde_json::to_string_pretty(&olympus_platform::runtime_settings::manifest())
                .expect("settings serialize")
        );
        return ExitCode::SUCCESS;
    }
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

    if env_lookup("OLYMPUS_ENV")
        .as_deref()
        .is_some_and(|env| !matches!(env, "production" | "development"))
    {
        return refuse(ReleaseConfigError::Invalid("OLYMPUS_ENV"));
    }

    if let Some(name) = olympus_platform::runtime_settings::missing(
        olympus_platform::runtime_settings::Binary::Orchestrator,
        &env_lookup,
    ) {
        return refuse(ReleaseConfigError::Missing(name));
    }

    let settings = match OrchestratorSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            let name = match err {
                olympus_platform::config::ConfigError::Invalid { var, .. }
                | olympus_platform::config::ConfigError::OutOfRange { var, .. } => var,
            };
            return refuse(ReleaseConfigError::Invalid(name));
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

    #[cfg(feature = "delivery-fixture-dispatch")]
    let delivery_enabled = env_lookup("OLYMPUS_GITHUB_REPOSITORIES").is_some();
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let delivery_enabled = env_lookup("OLYMPUS_ENV").as_deref().unwrap_or(
        olympus_platform::runtime_settings::default_value(
            olympus_platform::runtime_settings::Binary::Orchestrator,
            "OLYMPUS_ENV",
        )
        .expect("catalogued environment default"),
    ) == "production"
        || (env_lookup("OLYMPUS_GITHUB_REPOSITORIES").is_some()
            && std::path::Path::new("/var/run/secrets/kubernetes.io/serviceaccount/ca.crt")
                .is_file());
    let delivery = if delivery_enabled {
        match delivery_runtime::build(&env_lookup).await {
            Ok(runtime) => Some(runtime),
            Err(error) => return refuse(error),
        }
    } else {
        None
    };
    let delivery_executor = delivery
        .as_ref()
        .map(|runtime| (runtime.executor.clone(), runtime.ledger.clone()));
    let composed_worker = match worker(&settings, release, source, delivery_executor) {
        Ok(worker) => worker,
        Err(OrchestratorError::Worker(error)) => {
            let name = match error {
                olympus_orchestrator::worker::WorkerConfigError::Invalid(name)
                | olympus_orchestrator::worker::WorkerConfigError::DevelopmentOnly(name) => name,
            };
            return refuse(ReleaseConfigError::Invalid(name));
        }
        Err(OrchestratorError::Settings(error)) => {
            use olympus_postgres::storage::settings::SettingsError;
            let name = match error {
                SettingsError::MissingUrl => "OLYMPUS_DATABASE_URL",
                SettingsError::InvalidUrl => "OLYMPUS_DATABASE_URL",
                SettingsError::PoolMaxOutOfRange(_) => "OLYMPUS_DB_POOL_MAX",
                SettingsError::PoolMinAboveMax { .. } => "OLYMPUS_DB_POOL_MIN",
                SettingsError::AcquireTimeoutOutOfRange(_) => "OLYMPUS_DB_ACQUIRE_TIMEOUT_MS",
                SettingsError::Invalid { var, .. } => var,
            };
            return refuse(ReleaseConfigError::Invalid(name));
        }
        Err(OrchestratorError::Pool(_)) => {
            return refuse(ReleaseConfigError::Invalid("OLYMPUS_DATABASE_URL"));
        }
        Err(OrchestratorError::SlotFailed) => return ExitCode::FAILURE,
    };
    #[cfg(not(feature = "delivery-fixture-dispatch"))]
    let standalone_reaper = if delivery.is_none() {
        match delivery_runtime::standalone_reaper(&env_lookup) {
            Ok(reaper) => reaper,
            Err(error) => return refuse(error),
        }
    } else {
        None
    };
    #[cfg(feature = "delivery-fixture-dispatch")]
    let standalone_reaper: Option<olympus_app::agent_jobs::JobReaper> = None;
    let _telemetry = telemetry::init_tracing(SERVICE);
    let refresh = match mirror_refresh::start(&env_lookup) {
        Ok(refresh) => refresh,
        Err(error) => return refuse(error),
    };
    let (tools, reaper) = match delivery {
        Some(delivery) => (Some(delivery.tools), Some(delivery.reaper)),
        None => (None, standalone_reaper),
    };
    let background = if let Some(reaper) = reaper {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let mut reaper_stop = stopped.clone();
        // reason: main owns the handle and awaits it after sending stop
        #[allow(clippy::disallowed_methods)]
        let tools = tools.map(|tools| tokio::spawn(async move { tools.run(stopped).await }));
        // reason: main owns the handle and awaits it after sending stop
        #[allow(clippy::disallowed_methods)]
        let reaper = tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tokio::select! {
                    _ = tick.tick() => { reaper.pass().await; }
                    _ = reaper_stop.changed() => break,
                }
            }
        });
        Some((stop, tools, reaper))
    } else {
        None
    };

    // Register the signal handlers before announcing the process (see olympus-api).
    let signal = shutdown::signal();
    let background_stop = background.as_ref().map(|(stop, _, _)| stop.clone());
    // The background loops stop claiming at the signal, not after the step worker drained.
    let stop = async move {
        signal.await;
        if let Some(stop) = background_stop {
            stop.send_replace(true);
        }
    };
    println!("{}", json!({"event": "started", "service": SERVICE}));

    let result = match composed_worker {
        // Maintenance ends when the worker returns.
        Some((worker, (port, upkeep), observation)) => tokio::select! {
            result = run(settings, Some(worker), stop) => result,
            never = maintenance::run(port, Arc::new(SystemClock), upkeep, OpsMetrics::global()) => {
                match never {}
            }
            never = observe::run(observation) => match never {},
        },
        None => run(settings, None, stop).await,
    };
    if let Some(refresh) = refresh {
        refresh.abort();
        let _ = refresh.await;
    }
    if let Some((stop, tools, reaper)) = background {
        stop.send_replace(true);
        let wait = async {
            if let Some(tools) = tools {
                let _ = tools.await;
            }
            let _ = reaper.await;
        };
        if tokio::time::timeout(std::time::Duration::from_secs(610), wait)
            .await
            .is_err()
        {
            tracing::error!("delivery shutdown timed out");
        }
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "orchestrator failed");
            ExitCode::FAILURE
        }
    }
}
