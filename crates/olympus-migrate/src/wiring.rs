//! Adapter calls of `olympus-migrate`.

use std::path::Path;
use std::time::Duration;

use olympus_postgres::storage::{
    StorageError,
    lint::{self, LintError, LintViolation},
    migrate::{self, MigrationReport},
    pool,
    settings::DbSettings,
};

/// One connection holds the lock and one runs the migrations.
const POOL_MAX: u32 = 2;

pub async fn migrate(url: String, timeout: Duration) -> Result<MigrationReport, StorageError> {
    let pool = pool::connect(&DbSettings {
        url,
        pool_max: POOL_MAX,
        pool_min: 0,
        acquire_timeout_ms: 30_000,
        idle_timeout_ms: 300_000,
        max_lifetime_ms: 1_800_000,
    })
    .await?;
    let report = migrate::run_locked(&pool, timeout).await;
    pool.close().await;
    report
}

/// Whether `error` means another migration Job kept the lock for the whole timeout.
pub fn is_lock_timeout(error: &StorageError) -> bool {
    matches!(error, StorageError::MigrationLockTimeout)
}

pub fn lint(dir: &Path, above_version: i64) -> Result<Vec<LintViolation>, LintError> {
    lint::lint_dir(dir, above_version)
}
