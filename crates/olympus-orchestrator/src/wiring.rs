//! Composition root: the only module that names adapters.

use std::{sync::Arc, time::Duration};

use olympus_app::maintenance::Maintenance;
use olympus_integrations::{
    github::{GithubEndpoints, GithubReleaseDispatcher, HttpGithub, TokenMinter},
    settings::SettingsError as GithubSettingsError,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity, PgExecution,
    maintenance::PgMaintenance,
    outbox::PgOutbox,
    release::PgReleaseApproval,
    storage::{
        StorageError, pool,
        settings::{DbSettings, SettingsError},
    },
};

use crate::{
    release::{
        Release, ReleaseConfigError,
        deploy::{DEPLOY_POLL_MS, DEPLOY_WAIT_MS, DeployExecutor},
    },
    worker::{WorkerConfigError, WorkerPorts},
};

const DATABASE_URL_VAR: &str = "OLYMPUS_DATABASE_URL";
const RELEASE_VAR: &str = "OLYMPUS_RELEASE_DISPATCH";
const API_URL_VAR: &str = "OLYMPUS_GITHUB_API_URL";

#[derive(thiserror::Error, Debug)]
pub enum OrchestratorError {
    #[error("orchestrator I/O failed: {0}")]
    Settings(SettingsError),
    #[error("orchestrator I/O failed: {0}")]
    Pool(StorageError),
    #[error("invalid worker configuration: {0}")]
    Worker(#[from] WorkerConfigError),
    #[error("a dispatch slot panicked")]
    SlotFailed,
}

/// The ports of the worker loop and of the maintenance beside it.
pub type Ports = (WorkerPorts, Arc<dyn Maintenance>);

/// The worker's ports, or `None` when no database is configured.
pub fn ports(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<WorkerPorts>, OrchestratorError> {
    Ok(build(lookup)?.map(|(ports, _)| ports))
}

/// Builds the worker's ports and the maintenance port on one pool, or `None` when no database is
/// configured. The pool connects on first use.
pub fn build(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Option<Ports>, OrchestratorError> {
    if lookup(DATABASE_URL_VAR).is_none_or(|url| url.is_empty()) {
        return Ok(None);
    }
    let settings = DbSettings::from_lookup(lookup).map_err(OrchestratorError::Settings)?;
    let pool = pool::connect_lazy(&settings).map_err(OrchestratorError::Pool)?;
    let clock = Arc::new(SystemClock);
    let execution = Arc::new(PgExecution::new(pool.clone(), clock.clone()));
    let maintenance = Arc::new(PgMaintenance::new(pool.clone(), clock.clone()));
    let ports = WorkerPorts {
        queue: execution.clone(),
        engine: execution.clone(),
        housekeeping: execution,
        instances: Arc::new(PgCapacity::new(pool.clone(), clock.clone())),
        outbox: Arc::new(PgOutbox::new(pool, clock)),
    };
    Ok(Some((ports, maintenance)))
}

/// The release parts, or `None` when release mode is off. Nothing connects before the first use.
pub fn release(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Release>, ReleaseConfigError> {
    match lookup(RELEASE_VAR).as_deref() {
        None | Some("") => return Ok(None),
        Some("github") => {}
        Some(_) => return Err(ReleaseConfigError::InvalidValue(RELEASE_VAR)),
    }
    let clock = Arc::new(SystemClock);
    let minter = TokenMinter::from_lookup(lookup, clock.clone()).map_err(github_error)?;
    let endpoints = GithubEndpoints::from_lookup(lookup).map_err(github_error)?;
    if lookup(DATABASE_URL_VAR).is_none_or(|url| url.is_empty()) {
        return Err(ReleaseConfigError::Missing(DATABASE_URL_VAR));
    }
    let settings = DbSettings::from_lookup(lookup).map_err(database_error)?;
    let pool =
        pool::connect_lazy(&settings).map_err(|_| ReleaseConfigError::Invalid(DATABASE_URL_VAR))?;
    let github =
        HttpGithub::new(endpoints, minter).map_err(|_| ReleaseConfigError::Invalid(API_URL_VAR))?;
    let approvals = Arc::new(PgReleaseApproval::new(pool, clock));
    let deploy = Arc::new(DeployExecutor {
        dispatcher: Arc::new(GithubReleaseDispatcher::new(github, approvals.clone())),
        operations: approvals.clone(),
        poll: Duration::from_millis(DEPLOY_POLL_MS),
        wait: Duration::from_millis(DEPLOY_WAIT_MS),
    });
    Ok(Some(Release {
        deploy,
        operations: approvals,
    }))
}

fn github_error(error: GithubSettingsError) -> ReleaseConfigError {
    match error {
        GithubSettingsError::Missing(name) => ReleaseConfigError::Missing(name),
        GithubSettingsError::Invalid(name) => ReleaseConfigError::Invalid(name),
    }
}

/// The variable of a database setting that does not hold.
fn database_error(error: SettingsError) -> ReleaseConfigError {
    ReleaseConfigError::Invalid(match error {
        SettingsError::MissingUrl => return ReleaseConfigError::Missing(DATABASE_URL_VAR),
        SettingsError::PoolMaxOutOfRange(_) => "OLYMPUS_DB_POOL_MAX",
        SettingsError::PoolMinAboveMax { .. } => "OLYMPUS_DB_POOL_MIN",
        SettingsError::AcquireTimeoutOutOfRange(_) => "OLYMPUS_DB_ACQUIRE_TIMEOUT_MS",
        SettingsError::Invalid { var, .. } => var,
    })
}
