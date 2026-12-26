pub mod audit;
pub mod claims;

pub mod history;
pub mod lint;
pub mod migrate;
pub mod pool;
pub mod roles;
pub mod schema;
pub mod settings;

use chrono::{DateTime, NaiveDate, Utc};
use settings::SettingsError;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database pool timed out")]
    PoolTimeout,
    #[error("database error: {0}")]
    Database(sqlx::Error),
    #[error("migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("timed out waiting for the migration lock")]
    MigrationLockTimeout,
    #[error("settings error: {0}")]
    Settings(#[from] SettingsError),
    #[error("invalid input: {0}")]
    InvalidInput(String),
}
impl From<sqlx::Error> for StorageError {
    fn from(error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::PoolTimedOut => Self::PoolTimeout,
            other => Self::Database(other),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditCheckpoint {
    pub checkpoint_date: NaiveDate,
    pub last_seq: i64,
    pub last_hash: Vec<u8>,
    pub row_count: i64,
    pub created_at: DateTime<Utc>,
}
