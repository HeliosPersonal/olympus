use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    artifacts::{key::StorageKey, validation},
    clock::Clock,
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
};

pub mod store;
use store::{ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject};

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
    pub sha256: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct AttemptRecord {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: StepId,
    pub fencing_token: i64,
    pub status: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("run not found")]
    RunNotFound,
    #[error("injected failure")]
    Injected,
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
}
impl CatalogError {
    pub fn new<E: std::error::Error + Send + Sync + 'static>(value: E) -> Self {
        Self::Other(Box::new(value))
    }
}
impl From<std::io::Error> for CatalogError {
    fn from(value: std::io::Error) -> Self {
        Self::new(value)
    }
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
    Database(#[source] CatalogError),
}
impl From<CatalogError> for ArtifactError {
    fn from(value: CatalogError) -> Self {
        match value {
            CatalogError::RunNotFound => Self::RunNotFound,
            CatalogError::Injected => Self::Injected,
            other => Self::Database(other),
        }
    }
}
impl From<StoreError> for ArtifactError {
    fn from(value: StoreError) -> Self {
        match value {
            StoreError::TooLarge { .. } => Self::TooLarge,
            StoreError::ChecksumMismatch => Self::ChecksumMismatch,
            other => Self::Store(other),
        }
    }
}
impl From<validation::ArtifactValidationError> for ArtifactError {
    fn from(value: validation::ArtifactValidationError) -> Self {
        match value {
            validation::ArtifactValidationError::InvalidName => Self::InvalidName,
            validation::ArtifactValidationError::InvalidMediaType => Self::InvalidMediaType,
        }
    }
}
pub fn validate_name(name: &str) -> Result<(), ArtifactError> {
    validation::validate_name(name).map_err(Into::into)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadFailpoint {
    AfterRename,
    BeforeInsertCommit,
}

#[async_trait]
pub trait ArtifactCatalog: Send + Sync {
    async fn check_scope(&self, meta: &NewArtifact) -> Result<(), CatalogError>;
    async fn insert(
        &self,
        meta: &NewArtifact,
        id: ArtifactId,
        key: &StorageKey,
        object: &StoredObject,
        now: DateTime<Utc>,
        failpoint: Option<UploadFailpoint>,
    ) -> Result<ArtifactView, CatalogError>;
    async fn find(
        &self,
        project: ProjectId,
        artifact: ArtifactId,
    ) -> Result<Option<(ArtifactView, StorageKey)>, CatalogError>;
    async fn list_for_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<ArtifactView>, CatalogError>;
}
#[async_trait]
pub trait AttemptDirectory: Send + Sync {
    async fn find(&self, attempt: AttemptId) -> Result<Option<AttemptRecord>, CatalogError>;
}
#[async_trait]
pub trait RunDirectory: Send + Sync {
    async fn exists(&self, project: ProjectId, run: RunId) -> Result<bool, CatalogError>;
}

pub struct UploadArtifact {
    catalog: Arc<dyn ArtifactCatalog>,
    store: Arc<dyn ArtifactStore>,
    clock: Arc<dyn Clock>,
}
impl UploadArtifact {
    pub fn new(
        catalog: Arc<dyn ArtifactCatalog>,
        store: Arc<dyn ArtifactStore>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            catalog,
            store,
            clock,
        }
    }
    pub async fn execute(
        &self,
        meta: NewArtifact,
        body: ByteStream,
        limits: PutLimits,
    ) -> Result<ArtifactView, ArtifactError> {
        self.execute_with_failpoint(meta, body, limits, None).await
    }
    pub async fn execute_with_failpoint(
        &self,
        meta: NewArtifact,
        body: ByteStream,
        limits: PutLimits,
        failpoint: Option<UploadFailpoint>,
    ) -> Result<ArtifactView, ArtifactError> {
        upload(
            self.catalog.as_ref(),
            self.store.as_ref(),
            self.clock.as_ref(),
            meta,
            body,
            limits,
            failpoint,
        )
        .await
    }
}
pub struct OpenArtifact {
    catalog: Arc<dyn ArtifactCatalog>,
    store: Arc<dyn ArtifactStore>,
}
impl OpenArtifact {
    pub fn new(catalog: Arc<dyn ArtifactCatalog>, store: Arc<dyn ArtifactStore>) -> Self {
        Self { catalog, store }
    }
    pub async fn execute(
        &self,
        project: ProjectId,
        artifact: ArtifactId,
    ) -> Result<(ArtifactView, ObjectStream), ArtifactError> {
        open(
            self.catalog.as_ref(),
            self.store.as_ref(),
            project,
            artifact,
        )
        .await
    }
}
pub struct ListRunArtifacts {
    catalog: Arc<dyn ArtifactCatalog>,
}
impl ListRunArtifacts {
    pub fn new(catalog: Arc<dyn ArtifactCatalog>) -> Self {
        Self { catalog }
    }
    pub async fn execute(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<ArtifactView>, ArtifactError> {
        list_for_run(self.catalog.as_ref(), project, run).await
    }
}
pub struct VerifyArtifact {
    catalog: Arc<dyn ArtifactCatalog>,
    store: Arc<dyn ArtifactStore>,
}
impl VerifyArtifact {
    pub fn new(catalog: Arc<dyn ArtifactCatalog>, store: Arc<dyn ArtifactStore>) -> Self {
        Self { catalog, store }
    }
    pub async fn execute(
        &self,
        project: ProjectId,
        artifact: ArtifactId,
    ) -> Result<(), ArtifactError> {
        verify(
            self.catalog.as_ref(),
            self.store.as_ref(),
            project,
            artifact,
        )
        .await
    }
}

pub async fn upload(
    catalog: &dyn ArtifactCatalog,
    store: &dyn ArtifactStore,
    clock: &dyn Clock,
    meta: NewArtifact,
    body: ByteStream,
    limits: PutLimits,
    failpoint: Option<UploadFailpoint>,
) -> Result<ArtifactView, ArtifactError> {
    validate_name(&meta.name)?;
    validation::validate_media_type(&meta.media_type).map_err(ArtifactError::from)?;
    catalog.check_scope(&meta).await?;
    let id = ArtifactId(uuid::Uuid::now_v7());
    let key = StorageKey::new(meta.project_id, id);
    let stored = store.put(&key, body, limits).await?;
    if failpoint == Some(UploadFailpoint::AfterRename) {
        return Err(ArtifactError::Injected);
    }
    let result = if i64::try_from(stored.size).is_err() {
        Err(ArtifactError::TooLarge)
    } else {
        catalog
            .insert(&meta, id, &key, &stored, clock.now(), failpoint)
            .await
            .map_err(ArtifactError::from)
    };
    if result.is_err() && !matches!(result, Err(ArtifactError::Injected)) {
        let _ = store.delete(&key).await;
    }
    result
}
pub async fn open(
    catalog: &dyn ArtifactCatalog,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(ArtifactView, ObjectStream), ArtifactError> {
    let (view, key) = catalog
        .find(project, artifact)
        .await?
        .ok_or(ArtifactError::NotFound)?;
    match store.get(&key).await {
        Ok(object) => Ok((view, object)),
        Err(StoreError::NotFound) => Err(ArtifactError::Gone),
        Err(e) => Err(e.into()),
    }
}
pub async fn list_for_run(
    catalog: &dyn ArtifactCatalog,
    project: ProjectId,
    run: RunId,
) -> Result<Vec<ArtifactView>, ArtifactError> {
    Ok(catalog.list_for_run(project, run).await?)
}
pub async fn verify(
    catalog: &dyn ArtifactCatalog,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<(), ArtifactError> {
    let (view, key) = catalog
        .find(project, artifact)
        .await?
        .ok_or(ArtifactError::NotFound)?;
    let stored = store.head(&key).await?.ok_or(ArtifactError::Gone)?;
    if stored
        .sha256
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        != view.sha256
        || i64::try_from(stored.size).ok() != Some(view.size_bytes)
    {
        return Err(ArtifactError::ChecksumMismatch);
    }
    Ok(())
}
