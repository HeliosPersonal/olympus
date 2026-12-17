use std::process::ExitCode;
use std::sync::Arc;

use olympus_api::app::{AppState, build_router};
use olympus_core::clock::SystemClock;
use olympus_core::config::ApiSettings;
use olympus_core::{shutdown, telemetry};
use serde_json::json;

const SERVICE: &str = "olympus-api";

fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

#[tokio::main]
// The startup line is part of the process contract.
#[allow(clippy::print_stdout)]
async fn main() -> ExitCode {
    telemetry::init_tracing(SERVICE);

    let settings = match ApiSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            tracing::error!(error = %err, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };

    let listener = match tokio::net::TcpListener::bind(settings.bind).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(error = %err, bind = %settings.bind, "cannot bind the API port");
            return ExitCode::FAILURE;
        }
    };
    let addr = match listener.local_addr() {
        Ok(addr) => addr,
        Err(err) => {
            tracing::error!(error = %err, "cannot read the bound address");
            return ExitCode::FAILURE;
        }
    };

    // Register the signal handlers before announcing the process, so a SIGTERM sent right
    // after the started line is a graceful shutdown and not a default-action kill.
    let stop = shutdown::signal();
    println!(
        "{}",
        json!({"event": "started", "service": SERVICE, "addr": addr.to_string()})
    );

    let app = build_router(AppState::new(Arc::new(SystemClock)));
    match axum::serve(listener, app)
        .with_graceful_shutdown(stop)
        .await
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "server failed");
            ExitCode::FAILURE
        }
    }
}
