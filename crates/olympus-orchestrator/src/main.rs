use std::process::ExitCode;

use olympus_orchestrator::{run, wiring};
use olympus_platform::config::OrchestratorSettings;
use olympus_platform::{shutdown, telemetry};
use serde_json::json;

const SERVICE: &str = "olympus-orchestrator";

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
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

    let result = match wiring::execution(&env_lookup) {
        Ok(execution) => run(settings, execution, stop).await,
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
