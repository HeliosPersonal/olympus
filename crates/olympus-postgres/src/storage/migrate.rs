use std::time::Duration;

use super::StorageError;
use sqlx::{PgConnection, PgPool, migrate::Migrator};

static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Advisory lock key that lets one migration Job run at a time.
const LOCK_KEY: i64 = 0x4f4c594e;
const LOCK_RETRY: Duration = Duration::from_millis(500);

pub fn migrator() -> &'static Migrator {
    &MIGRATOR
}

pub async fn run(pool: &PgPool) -> Result<(), StorageError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationReport {
    pub applied: u64,
    pub last_version: i64,
    pub waited_ms: u64,
}

/// [`run`] under an advisory lock, so that concurrent callers apply each migration once.
///
/// The pool needs two connections: one holds the lock while the other migrates.
pub async fn run_locked(pool: &PgPool, timeout: Duration) -> Result<MigrationReport, StorageError> {
    let mut holder = pool.acquire().await?;
    // The lock belongs to the session, so the session must not return to the pool.
    holder.close_on_drop();
    let waited = lock(&mut holder, timeout).await?;
    let report = migrate_locked(pool, &mut holder, waited).await;
    // The result of the migration stands: closing the session releases the lock anyway.
    let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(LOCK_KEY)
        .execute(&mut *holder)
        .await;
    report
}

/// Tries the lock until `timeout` has passed and returns the time waited.
async fn lock(conn: &mut PgConnection, timeout: Duration) -> Result<Duration, StorageError> {
    let mut waited = Duration::ZERO;
    loop {
        let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(LOCK_KEY)
            .fetch_one(&mut *conn)
            .await?;
        if held {
            return Ok(waited);
        }
        if waited >= timeout {
            return Err(StorageError::MigrationLockTimeout);
        }
        let pause = LOCK_RETRY.min(timeout - waited);
        tokio::time::sleep(pause).await;
        waited += pause;
    }
}

async fn migrate_locked(
    pool: &PgPool,
    holder: &mut PgConnection,
    waited: Duration,
) -> Result<MigrationReport, StorageError> {
    let before = applied_rows(holder).await?.0;
    run(pool).await?;
    let (after, last_version) = applied_rows(holder).await?;
    Ok(MigrationReport {
        applied: u64::try_from(after - before).unwrap_or(0),
        last_version,
        waited_ms: u64::try_from(waited.as_millis()).unwrap_or(u64::MAX),
    })
}

/// The number of applied migrations and the highest applied version.
async fn applied_rows(conn: &mut PgConnection) -> Result<(i64, i64), StorageError> {
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(&mut *conn)
        .await?;
    if !exists {
        return Ok((0, 0));
    }
    Ok(sqlx::query_as(
        "SELECT count(*), coalesce(max(version), 0) FROM _sqlx_migrations WHERE success",
    )
    .fetch_one(&mut *conn)
    .await?)
}
