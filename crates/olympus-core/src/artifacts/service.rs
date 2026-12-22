//! Compatibility forwarding for the artifact use cases.

use super::store::{ArtifactStore, ByteStream, ObjectStream, PutLimits};
use crate::clock::Clock;
use crate::ids::{ArtifactId, ProjectId, RunId};
use olympus_postgres::PgArtifactCatalog;
use olympus_postgres::PgPool;

#[cfg(any(test, feature = "testing"))]
pub use olympus_app::artifacts::UploadFailpoint;
pub use olympus_app::artifacts::{ArtifactError, ArtifactView, NewArtifact, validate_name};

pub async fn upload(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    clock: &dyn Clock,
    meta: NewArtifact,
    body: ByteStream,
    limits: PutLimits,
) -> Result<ArtifactView, ArtifactError> {
    olympus_app::artifacts::upload(
        &PgArtifactCatalog::new(pool.clone()),
        store,
        clock,
        meta,
        body,
        limits,
        None,
    )
    .await
}

#[cfg(any(test, feature = "testing"))]
pub async fn upload_with_failpoint(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    clock: &dyn Clock,
    meta: NewArtifact,
    body: ByteStream,
    limits: PutLimits,
    at: UploadFailpoint,
) -> Result<ArtifactView, ArtifactError> {
    olympus_app::artifacts::upload(
        &PgArtifactCatalog::new(pool.clone()),
        store,
        clock,
        meta,
        body,
        limits,
        Some(at),
    )
    .await
}

pub async fn open(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(ArtifactView, ObjectStream), ArtifactError> {
    olympus_app::artifacts::open(
        &PgArtifactCatalog::new(pool.clone()),
        store,
        project,
        artifact,
    )
    .await
}

pub async fn list_for_run(
    pool: &PgPool,
    project: ProjectId,
    run: RunId,
) -> Result<Vec<ArtifactView>, ArtifactError> {
    olympus_app::artifacts::list_for_run(&PgArtifactCatalog::new(pool.clone()), project, run).await
}

pub async fn verify(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(), ArtifactError> {
    olympus_app::artifacts::verify(
        &PgArtifactCatalog::new(pool.clone()),
        store,
        project,
        artifact,
    )
    .await
}
