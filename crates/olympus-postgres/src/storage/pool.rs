use super::{StorageError, settings::DbSettings};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::time::Duration;

pub async fn connect(settings: &DbSettings) -> Result<PgPool, StorageError> {
    Ok(PgPoolOptions::new()
        .max_connections(settings.pool_max)
        .min_connections(settings.pool_min)
        .acquire_timeout(Duration::from_millis(settings.acquire_timeout_ms))
        .idle_timeout(Duration::from_millis(settings.idle_timeout_ms))
        .max_lifetime(Duration::from_millis(settings.max_lifetime_ms))
        .connect(&settings.url)
        .await?)
}

pub fn connect_lazy(settings: &DbSettings) -> Result<PgPool, StorageError> {
    Ok(PgPoolOptions::new()
        .max_connections(settings.pool_max)
        .min_connections(settings.pool_min)
        .acquire_timeout(Duration::from_millis(settings.acquire_timeout_ms))
        .idle_timeout(Duration::from_millis(settings.idle_timeout_ms))
        .max_lifetime(Duration::from_millis(settings.max_lifetime_ms))
        .connect_lazy(&settings.url)?)
}
