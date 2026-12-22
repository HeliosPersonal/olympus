//! Composition root: the only module that names adapters.

use std::sync::Arc;

use olympus_app::capacity::InstanceRegistry;
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity, PgExecution,
    storage::{
        StorageError, pool,
        settings::{DbSettings, SettingsError},
    },
};

const DATABASE_URL_VAR: &str = "OLYMPUS_DATABASE_URL";

#[derive(thiserror::Error, Debug)]
pub enum OrchestratorError {
    #[error("orchestrator I/O failed: {0}")]
    Settings(SettingsError),
    #[error("orchestrator I/O failed: {0}")]
    Pool(StorageError),
}

type Adapters = (Arc<PgExecution>, Arc<dyn InstanceRegistry>);

/// Builds the execution adapter, or `None` when no database is configured.
/// The pool connects on first use.
pub fn execution(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Adapters>, OrchestratorError> {
    if lookup(DATABASE_URL_VAR).is_none_or(|url| url.is_empty()) {
        return Ok(None);
    }
    let settings = DbSettings::from_lookup(lookup).map_err(OrchestratorError::Settings)?;
    let pool = pool::connect_lazy(&settings).map_err(OrchestratorError::Pool)?;
    let clock = Arc::new(SystemClock);
    Ok(Some((
        Arc::new(PgExecution::new(pool.clone(), clock.clone())),
        Arc::new(PgCapacity::new(pool, clock)),
    )))
}
