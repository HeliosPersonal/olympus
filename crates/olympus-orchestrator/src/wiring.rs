//! Composition root: the only module that names adapters.

use std::sync::Arc;

use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity, PgExecution,
    outbox::PgOutbox,
    storage::{
        StorageError, pool,
        settings::{DbSettings, SettingsError},
    },
};

use crate::worker::{WorkerConfigError, WorkerPorts};

const DATABASE_URL_VAR: &str = "OLYMPUS_DATABASE_URL";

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

/// Builds the worker's ports on one pool, or `None` when no database is configured.
/// The pool connects on first use.
pub fn ports(
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<WorkerPorts>, OrchestratorError> {
    if lookup(DATABASE_URL_VAR).is_none_or(|url| url.is_empty()) {
        return Ok(None);
    }
    let settings = DbSettings::from_lookup(lookup).map_err(OrchestratorError::Settings)?;
    let pool = pool::connect_lazy(&settings).map_err(OrchestratorError::Pool)?;
    let clock = Arc::new(SystemClock);
    let execution = Arc::new(PgExecution::new(pool.clone(), clock.clone()));
    Ok(Some(WorkerPorts {
        queue: execution.clone(),
        engine: execution.clone(),
        housekeeping: execution,
        instances: Arc::new(PgCapacity::new(pool.clone(), clock.clone())),
        outbox: Arc::new(PgOutbox::new(pool, clock)),
    }))
}
