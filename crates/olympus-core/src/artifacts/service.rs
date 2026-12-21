//! Sealed artifact uploads and reads (T8). The `artifact` row is the only readability gate.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row, postgres::PgRow};

use super::key::StorageKey;
use super::store::{ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError};
use crate::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, new_id},
    storage::history::{self, NewHistory},
};

#[derive(Debug, Clone)]
pub struct NewArtifact {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: Option<StepId>,
    pub attempt_id: Option<AttemptId>,
    pub name: String,
    pub media_type: String,
    pub created_by: Actor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactView {
    pub id: ArtifactId,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: Option<StepId>,
    pub attempt_id: Option<AttemptId>,
    pub name: String,
    pub media_type: String,
    pub size_bytes: i64,
    /// Lowercase hex.
    pub sha256: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("injected failure")]
    Injected,
    #[error("invalid artifact name")]
    InvalidName,
    #[error("invalid media type")]
    InvalidMediaType,
    #[error("run not found")]
    RunNotFound,
    #[error("artifact exceeds the size limit")]
    TooLarge,
    #[error("checksum mismatch")]
    ChecksumMismatch,
    #[error("artifact not found")]
    NotFound,
    #[error("artifact object is gone")]
    Gone,
    #[error("store: {0}")]
    Store(StoreError),
    #[error("database: {0}")]
    Database(#[from] sqlx::Error),
}

impl From<StoreError> for ArtifactError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::TooLarge { .. } => Self::TooLarge,
            StoreError::ChecksumMismatch => Self::ChecksumMismatch,
            other => Self::Store(other),
        }
    }
}

impl From<crate::storage::StorageError> for ArtifactError {
    fn from(error: crate::storage::StorageError) -> Self {
        match error {
            crate::storage::StorageError::Database(e) => Self::Database(e),
            crate::storage::StorageError::PoolTimeout => Self::Database(sqlx::Error::PoolTimedOut),
            other => Self::Database(sqlx::Error::Protocol(other.to_string())),
        }
    }
}

#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy)]
pub enum UploadFailpoint {
    AfterRename,
    BeforeInsertCommit,
}

#[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failpoint {
    AfterRename,
    BeforeInsertCommit,
}

impl From<olympus_domain::artifacts::validation::ArtifactValidationError> for ArtifactError {
    fn from(error: olympus_domain::artifacts::validation::ArtifactValidationError) -> Self {
        match error {
            olympus_domain::artifacts::validation::ArtifactValidationError::InvalidName => {
                Self::InvalidName
            }
            olympus_domain::artifacts::validation::ArtifactValidationError::InvalidMediaType => {
                Self::InvalidMediaType
            }
        }
    }
}
pub fn validate_name(name: &str) -> Result<(), ArtifactError> {
    olympus_domain::artifacts::validation::validate_name(name).map_err(Into::into)
}
fn validate_media_type(value: &str) -> Result<(), ArtifactError> {
    olympus_domain::artifacts::validation::validate_media_type(value).map_err(Into::into)
}

fn view(row: &PgRow) -> Result<ArtifactView, sqlx::Error> {
    let sha: Vec<u8> = row.try_get("sha256")?;
    Ok(ArtifactView {
        id: olympus_domain::ids::ArtifactId::from_uuid(row.try_get::<uuid::Uuid, _>("id")?),
        project_id: olympus_domain::ids::ProjectId::from_uuid(
            row.try_get::<uuid::Uuid, _>("project_id")?,
        ),
        run_id: olympus_domain::ids::RunId::from_uuid(row.try_get::<uuid::Uuid, _>("run_id")?),
        step_id: row
            .try_get::<Option<uuid::Uuid>, _>("step_id")?
            .map(olympus_domain::ids::StepId::from_uuid),
        attempt_id: row
            .try_get::<Option<uuid::Uuid>, _>("attempt_id")?
            .map(olympus_domain::ids::AttemptId::from_uuid),
        name: row.try_get("name")?,
        media_type: row.try_get("media_type")?,
        size_bytes: row.try_get("size_bytes")?,
        sha256: hex::encode(sha),
        created_at: row.try_get("created_at")?,
    })
}

const COLUMNS: &str =
    "id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, created_at";

pub async fn upload(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    clock: &dyn Clock,
    meta: NewArtifact,
    body: ByteStream,
    limits: PutLimits,
) -> Result<ArtifactView, ArtifactError> {
    execute(pool, store, clock, meta, body, limits, None).await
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
    let at = match at {
        UploadFailpoint::AfterRename => Failpoint::AfterRename,
        UploadFailpoint::BeforeInsertCommit => Failpoint::BeforeInsertCommit,
    };
    execute(pool, store, clock, meta, body, limits, Some(at)).await
}

async fn check_scope(pool: &PgPool, meta: &NewArtifact) -> Result<(), ArtifactError> {
    let run: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM olympus.run WHERE id = $1 AND project_id = $2")
            .bind(meta.run_id.as_uuid())
            .bind(meta.project_id.as_uuid())
            .fetch_optional(pool)
            .await?;
    if run.is_none() {
        return Err(ArtifactError::RunNotFound);
    }
    if let Some(step) = meta.step_id {
        let found: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM olympus.step WHERE id = $1 AND project_id = $2 AND run_id = $3",
        )
        .bind(step.as_uuid())
        .bind(meta.project_id.as_uuid())
        .bind(meta.run_id.as_uuid())
        .fetch_optional(pool)
        .await?;
        if found.is_none() {
            return Err(ArtifactError::RunNotFound);
        }
    }
    if let Some(attempt) = meta.attempt_id {
        let found: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM olympus.attempt WHERE id = $1 AND project_id = $2 AND run_id = $3",
        )
        .bind(attempt.as_uuid())
        .bind(meta.project_id.as_uuid())
        .bind(meta.run_id.as_uuid())
        .fetch_optional(pool)
        .await?;
        if found.is_none() {
            return Err(ArtifactError::RunNotFound);
        }
    }
    Ok(())
}

async fn execute(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    clock: &dyn Clock,
    meta: NewArtifact,
    body: ByteStream,
    limits: PutLimits,
    fail: Option<Failpoint>,
) -> Result<ArtifactView, ArtifactError> {
    validate_name(&meta.name)?;
    validate_media_type(&meta.media_type)?;
    check_scope(pool, &meta).await?;

    let id = ArtifactId(new_id());
    let key = StorageKey::new(meta.project_id, id);
    let stored = store.put(&key, body, limits).await?;
    if fail == Some(Failpoint::AfterRename) {
        return Err(ArtifactError::Injected);
    }

    let result = insert(pool, clock, &meta, id, &key, &stored, fail).await;
    if result.is_err() && !matches!(result, Err(ArtifactError::Injected)) {
        let _ = store.delete(&key).await;
    }
    result
}

async fn insert(
    pool: &PgPool,
    clock: &dyn Clock,
    meta: &NewArtifact,
    id: ArtifactId,
    key: &StorageKey,
    stored: &super::store::StoredObject,
    fail: Option<Failpoint>,
) -> Result<ArtifactView, ArtifactError> {
    let now = clock.now();
    let size = i64::try_from(stored.size).map_err(|_| ArtifactError::TooLarge)?;
    let mut tx = pool.begin().await?;
    let row = sqlx::query(&format!(
        "INSERT INTO olympus.artifact (id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, storage_key, created_by, created_at) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING {COLUMNS}"
    ))
    .bind(id.as_uuid())
    .bind(meta.project_id.as_uuid())
    .bind(meta.run_id.as_uuid())
    .bind(meta.step_id.map(|id| id.as_uuid()))
    .bind(meta.attempt_id.map(|id| id.as_uuid()))
    .bind(&meta.name)
    .bind(&meta.media_type)
    .bind(size)
    .bind(stored.sha256.as_slice())
    .bind(key.as_str())
    .bind(meta.created_by.as_history_string())
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    history::append(
        &mut tx,
        &NewHistory {
            project_id: meta.project_id,
            run_id: meta.run_id,
            step_id: meta.step_id,
            attempt_id: meta.attempt_id,
            event_name: "artifact.artifact.sealed",
            from_status: None,
            to_status: None,
            cause: None,
            actor: meta.created_by.clone(),
            payload: serde_json::json!({
                "schema_version": 1,
                "artifact_id": id,
                "size_bytes": size,
                "sha256": hex::encode(stored.sha256),
            }),
            occurred_at: now,
        },
    )
    .await?;
    if fail == Some(Failpoint::BeforeInsertCommit) {
        return Err(ArtifactError::Injected);
    }
    tx.commit().await?;
    Ok(view(&row)?)
}

async fn find(
    pool: &PgPool,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(ArtifactView, StorageKey), ArtifactError> {
    let row = sqlx::query(&format!(
        "SELECT {COLUMNS}, storage_key FROM olympus.artifact WHERE id = $1 AND project_id = $2"
    ))
    .bind(artifact.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(pool)
    .await?
    .ok_or(ArtifactError::NotFound)?;
    let key: String = row.try_get("storage_key")?;
    let key = StorageKey::parse(&key)
        .map_err(|e| ArtifactError::Database(sqlx::Error::Decode(Box::new(e))))?;
    Ok((view(&row)?, key))
}

pub async fn open(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(ArtifactView, ObjectStream), ArtifactError> {
    let (view, key) = find(pool, project, artifact).await?;
    match store.get(&key).await {
        Ok(stream) => Ok((view, stream)),
        Err(StoreError::NotFound) => Err(ArtifactError::Gone),
        Err(e) => Err(e.into()),
    }
}

pub async fn list_for_run(
    pool: &PgPool,
    project: ProjectId,
    run: RunId,
) -> Result<Vec<ArtifactView>, ArtifactError> {
    let rows = sqlx::query(&format!(
        "SELECT {COLUMNS} FROM olympus.artifact WHERE project_id = $1 AND run_id = $2 ORDER BY created_at, id"
    ))
    .bind(project.as_uuid())
    .bind(run.as_uuid())
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(view).collect::<Result<_, _>>()?)
}

pub async fn verify(
    pool: &PgPool,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(), ArtifactError> {
    let (view, key) = find(pool, project, artifact).await?;
    let stored = store.head(&key).await?.ok_or(ArtifactError::Gone)?;
    if hex::encode(stored.sha256) != view.sha256
        || i64::try_from(stored.size).ok() != Some(view.size_bytes)
    {
        return Err(ArtifactError::ChecksumMismatch);
    }
    Ok(())
}
