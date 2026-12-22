//! Composition of artifact ports with PostgreSQL adapters.
use olympus_app::artifacts::{ArtifactCatalog, AttemptDirectory, RunDirectory};
use olympus_postgres::PgPool;
use olympus_postgres::{PgArtifactCatalog, PgAttemptDirectory, PgRunDirectory};
use std::sync::Arc;

pub fn artifact_catalog(pool: &PgPool) -> Arc<dyn ArtifactCatalog> {
    Arc::new(PgArtifactCatalog::new(pool.clone()))
}
pub fn attempt_directory(pool: &PgPool) -> Arc<dyn AttemptDirectory> {
    Arc::new(PgAttemptDirectory::new(pool.clone()))
}
pub fn run_directory(pool: &PgPool) -> Arc<dyn RunDirectory> {
    Arc::new(PgRunDirectory::new(pool.clone()))
}
