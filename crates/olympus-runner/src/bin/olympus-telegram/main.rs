//! `olympus-telegram`: the single-replica long-poll gateway. It has no database access.

mod wiring;

use std::{collections::BTreeMap, process::ExitCode};

use olympus_platform::{shutdown, telemetry};

const SERVICE: &str = "olympus-telegram";

#[tokio::main]
async fn main() -> ExitCode {
    let _telemetry = telemetry::init_tracing(SERVICE);
    let env: BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let gateway = match wiring::gateway(&|name| env.get(name).cloned()) {
        Ok(gateway) => gateway,
        Err(error) => {
            tracing::error!(%error, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };
    // Register the signal handlers before announcing the process.
    let stop = shutdown::signal();
    tracing::info!("started");
    gateway.run(stop).await;
    ExitCode::SUCCESS
}
