//! Composition root: the only module that names adapters.

use std::sync::Arc;

use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgExecution,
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

/// Builds the execution adapter, or `None` when no database is configured.
/// The pool connects on first use.
pub fn execution(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Arc<PgExecution>>, OrchestratorError> {
    if lookup(DATABASE_URL_VAR).is_none_or(|url| url.is_empty()) {
        return Ok(None);
    }
    let settings = DbSettings::from_lookup(lookup).map_err(OrchestratorError::Settings)?;
    let pool = pool::connect_lazy(&settings).map_err(OrchestratorError::Pool)?;
    Ok(Some(Arc::new(PgExecution::new(
        pool,
        Arc::new(SystemClock),
    ))))
}
