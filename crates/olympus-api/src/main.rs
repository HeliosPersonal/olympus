use std::process::ExitCode;
use std::sync::Arc;

use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_blobstore::PvcStore;
use olympus_blobstore::config::ArtifactSettings;
use olympus_platform::clock::SystemClock;
use olympus_platform::config::ApiSettings;
use olympus_platform::{shutdown, telemetry};
use serde_json::json;

#[cfg(feature = "fixture")]
mod fixture_cost;

const SERVICE: &str = "olympus-api";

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

    let settings = match ApiSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            tracing::error!(error = %err, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };

    let auth = match AuthConfig::from_lookup(env_lookup) {
        Ok(auth) => auth,
        Err(err) => {
            tracing::error!(error = %err, "invalid authentication configuration");
            return ExitCode::FAILURE;
        }
    };
    let artifact_settings = match ArtifactSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            tracing::error!(error = %err, "invalid artifact configuration");
            return ExitCode::FAILURE;
        }
    };
    let artifact_store = match PvcStore::open(artifact_settings.root.clone()).await {
        Ok(store) => store,
        Err(err) => {
            tracing::error!(error = %err, "cannot open the artifact store");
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

    let db_settings = match olympus_postgres::storage::settings::DbSettings::from_lookup(&|key| {
        env_lookup(key).or_else(|| {
            if key == "OLYMPUS_DATABASE_URL" {
                tracing::warn!("database URL is unconfigured");
                Some("postgres://olympus_app@127.0.0.1:1/unconfigured".into())
            } else {
                None
            }
        })
    }) {
        Ok(value) => value,
        Err(err) => {
            tracing::error!(error = %err, "invalid database configuration");
            return ExitCode::FAILURE;
        }
    };
    let pool = match olympus_postgres::storage::pool::connect_lazy(&db_settings) {
        Ok(pool) => pool,
        Err(err) => {
            tracing::error!(error = %err, "invalid database URL");
            return ExitCode::FAILURE;
        }
    };
    let state = AppState::new(pool, Arc::new(SystemClock))
        .with_artifacts(Arc::new(artifact_store), artifact_settings.max_bytes);
    #[cfg(feature = "fixture")]
    let state = if env_lookup("OLYMPUS_ENV").as_deref() == Some("development")
        && env_lookup("OLYMPUS_FIXTURE_COST").as_deref() == Some("fake")
    {
        state.with_cost(Arc::new(fixture_cost::FixtureCost))
    } else {
        state
    };
    let app = build_router_with_auth(state, auth);
    match axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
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
