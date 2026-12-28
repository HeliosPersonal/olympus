use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use olympus_api::{
    app::{AppState, build_agent_router, build_router_with_auth, build_split_main_router},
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

fn config_failure(name: &'static str, reason: &'static str) -> ExitCode {
    let _ = writeln!(
        std::io::stderr(),
        "{}",
        json!({"event":"startup_failed","reason":reason,"name":name})
    );
    ExitCode::from(78)
}

struct UnconfiguredMirror;

#[async_trait::async_trait]
impl olympus_app::worktrees::mirror::RepositoryMirror for UnconfiguredMirror {
    async fn fetch(
        &self,
        _slug: &str,
        _remote_url: &str,
    ) -> Result<
        olympus_app::worktrees::mirror::MirrorHead,
        olympus_app::worktrees::mirror::MirrorError,
    > {
        Err(olympus_app::worktrees::mirror::MirrorError::NoDefaultBranch)
    }

    async fn default_head(
        &self,
        _slug: &str,
    ) -> Result<
        Option<olympus_app::worktrees::mirror::MirrorHead>,
        olympus_app::worktrees::mirror::MirrorError,
    > {
        Ok(None)
    }
}

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

#[tokio::main]
// reason: The startup line is part of the process contract.
#[allow(clippy::print_stdout)]
async fn main() -> ExitCode {
    if let Some(name) = olympus_platform::runtime_settings::missing(
        olympus_platform::runtime_settings::Binary::Api,
        &env_lookup,
    ) {
        return config_failure(name, "missing_config");
    }
    let settings = match ApiSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            let name = match err {
                olympus_platform::config::ConfigError::Invalid { var, .. }
                | olympus_platform::config::ConfigError::OutOfRange { var, .. } => var,
            };
            return config_failure(name, "invalid_config");
        }
    };

    let auth = match AuthConfig::from_lookup(env_lookup) {
        Ok(auth) => auth,
        Err(err) => {
            use olympus_api::auth::config::AuthConfigError;
            let name = match err {
                AuthConfigError::Missing(name)
                | AuthConfigError::MissingOrInvalid(name)
                | AuthConfigError::InvalidHttpsUrl(name) => name,
                AuthConfigError::Invalid("agent token key")
                | AuthConfigError::AgentTokenKeyLength => "OLYMPUS_AGENT_TOKEN_KEY",
                AuthConfigError::Invalid("GitHub pins") => "OLYMPUS_GITHUB_PINS",
                AuthConfigError::Invalid("trusted proxy CIDR") => "OLYMPUS_TRUSTED_PROXY_CIDRS",
                AuthConfigError::Invalid(name) => name,
            };
            return config_failure(name, "invalid_config");
        }
    };
    let artifact_settings = match ArtifactSettings::from_lookup(&env_lookup) {
        Ok(settings) => settings,
        Err(err) => {
            use olympus_blobstore::config::ArtifactConfigError;
            let (name, reason) = match err {
                ArtifactConfigError::Missing { var } => (var, "missing_config"),
                ArtifactConfigError::Invalid { var, .. }
                | ArtifactConfigError::OutOfRange { var, .. }
                | ArtifactConfigError::NotWritable { var, .. } => (var, "invalid_config"),
            };
            return config_failure(name, reason);
        }
    };
    let artifact_store = match PvcStore::open(artifact_settings.root.clone()).await {
        Ok(store) => store,
        Err(_) => {
            return config_failure("OLYMPUS_ARTIFACT_ROOT", "invalid_config");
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

    let agent_listener = if let Some(bind) = settings.agent_bind {
        match tokio::net::TcpListener::bind(bind).await {
            Ok(listener) => Some(listener),
            Err(err) => {
                tracing::error!(error = %err, %bind, "cannot bind the agent API port");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };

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
            use olympus_postgres::storage::settings::SettingsError;
            let name = match err {
                SettingsError::MissingUrl => "OLYMPUS_DATABASE_URL",
                SettingsError::InvalidUrl => "OLYMPUS_DATABASE_URL",
                SettingsError::PoolMaxOutOfRange(_) => "OLYMPUS_DB_POOL_MAX",
                SettingsError::PoolMinAboveMax { .. } => "OLYMPUS_DB_POOL_MIN",
                SettingsError::AcquireTimeoutOutOfRange(_) => "OLYMPUS_DB_ACQUIRE_TIMEOUT_MS",
                SettingsError::Invalid { var, .. } => var,
            };
            return config_failure(name, "invalid_config");
        }
    };
    let pool = match olympus_postgres::storage::pool::connect_lazy(&db_settings) {
        Ok(pool) => pool,
        Err(_) => {
            return config_failure("OLYMPUS_DATABASE_URL", "invalid_config");
        }
    };
    let mut state = AppState::new(pool.clone(), Arc::new(SystemClock))
        .with_artifacts(Arc::new(artifact_store), artifact_settings.max_bytes);
    let unavailable = Arc::new(UnconfiguredMirror);
    state.runs = Arc::new(
        olympus_postgres::PgRunCommands::new(pool.clone(), Arc::new(SystemClock))
            .with_mirror(unavailable.clone()),
    );
    state.tasks = Arc::new(
        olympus_postgres::PgTaskBoard::new(pool.clone(), Arc::new(SystemClock))
            .with_mirror(unavailable),
    );
    if env_lookup("OLYMPUS_REPO_CACHE").is_some() || env_lookup("OLYMPUS_WORKTREE_ROOT").is_some() {
        let settings =
            match olympus_integrations::settings::WorktreeSettings::from_lookup(&env_lookup) {
                Ok(settings) => settings,
                Err(error) => {
                    let (name, reason) = match error {
                        olympus_integrations::settings::SettingsError::Missing(name) => {
                            (name, "missing_config")
                        }
                        olympus_integrations::settings::SettingsError::Invalid(name) => {
                            (name, "invalid_config")
                        }
                    };
                    return config_failure(name, reason);
                }
            };
        let mirror = Arc::new(olympus_integrations::mirror::GitMirror::new(&settings));
        state.runs = Arc::new(
            olympus_postgres::PgRunCommands::new(pool.clone(), Arc::new(SystemClock))
                .with_mirror(mirror.clone()),
        );
        state.tasks = Arc::new(
            olympus_postgres::PgTaskBoard::new(pool.clone(), Arc::new(SystemClock))
                .with_mirror(mirror.clone()),
        );
        state.source_revision = Some(Arc::new(
            olympus_app::worktrees::mirror::MirrorSourceRevision::new(
                Arc::new(
                    olympus_postgres::workflow::role_branch::PgRoleBranches::new(
                        pool,
                        Arc::new(SystemClock),
                    ),
                ),
                mirror,
            ),
        ));
    }
    #[cfg(feature = "fixture")]
    let state = if env_lookup("OLYMPUS_ENV").as_deref() == Some("development")
        && env_lookup("OLYMPUS_FIXTURE_COST").as_deref() == Some("fake")
    {
        state.with_cost(Arc::new(fixture_cost::FixtureCost))
    } else {
        state
    };
    let agent_app = agent_listener
        .as_ref()
        .map(|_| build_agent_router(state.clone(), auth.clone()));
    let app = if agent_listener.is_some() {
        build_split_main_router(state, auth)
    } else {
        build_router_with_auth(state, auth)
    };
    let _telemetry = telemetry::init_tracing(SERVICE);
    let mut started = json!({"event": "started", "service": SERVICE, "addr": addr.to_string()});
    if let Some(listener) = &agent_listener {
        match listener.local_addr() {
            Ok(addr) => started["agent_addr"] = json!(addr.to_string()),
            Err(err) => {
                tracing::error!(error = %err, "cannot read agent address");
                return ExitCode::FAILURE;
            }
        }
    }
    let stop = shutdown::signal();
    println!("{}", started);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let shutdown_task = tokio::spawn(async move {
        stop.await;
        let _ = shutdown_tx.send(true);
    });
    let wait = |mut rx: tokio::sync::watch::Receiver<bool>| async move {
        if !*rx.borrow() {
            let _ = rx.changed().await;
        }
    };
    let main_server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(wait(shutdown_rx.clone()));
    let result = if let (Some(listener), Some(app)) = (agent_listener, agent_app) {
        let agent_server = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(wait(shutdown_rx));
        tokio::try_join!(main_server, agent_server).map(|_| ())
    } else {
        main_server.await
    };
    shutdown_task.abort();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "server failed");
            ExitCode::FAILURE
        }
    }
}
