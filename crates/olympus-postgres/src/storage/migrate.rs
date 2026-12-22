use super::StorageError;
use sqlx::{PgPool, migrate::Migrator};

static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

pub fn migrator() -> &'static Migrator {
    &MIGRATOR
}

pub async fn run(pool: &PgPool) -> Result<(), StorageError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}
