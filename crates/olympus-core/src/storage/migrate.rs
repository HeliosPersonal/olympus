use super::StorageError;
use sqlx::{migrate::Migrator, PgPool};

static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

pub fn migrator() -> &'static Migrator {
    &MIGRATOR
}

pub async fn run(pool: &PgPool) -> Result<(), StorageError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}
