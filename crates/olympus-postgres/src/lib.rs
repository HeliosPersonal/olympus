pub mod agent;
pub mod agent_jobs;
pub mod artifact_migration;
mod capacity;
pub mod delivery;
pub mod evidence;
mod execution;
pub mod identity;
pub mod inbox;
pub mod maintenance;
mod members;
pub mod mirror;
pub mod outbox;
pub mod owner_channel;
pub mod profiles;
mod projects;
mod reads;
pub mod release;
mod runs;
pub mod storage;
mod tasks;
pub mod tools;
pub mod usage;
mod webhooks;
pub mod workflow;

pub(crate) use olympus_domain::{clock, domain};
pub(crate) mod ids {
    pub use olympus_domain::ids::*;

    pub fn new_id() -> uuid::Uuid {
        uuid::Uuid::now_v7()
    }
}

use async_trait::async_trait;
pub use capacity::PgCapacity;
use chrono::{DateTime, Utc};
pub use execution::PgExecution;
pub use identity::PgIdentity;
pub use members::PgMemberAdmin;
use olympus_app::artifacts::{
    ArtifactCatalog, ArtifactView, AttemptDirectory, AttemptRecord, CatalogError, NewArtifact,
    RunDirectory, store::StoredObject,
};
use olympus_domain::{
    artifacts::key::StorageKey,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
};
pub use projects::PgProjectRegistry;
pub use reads::PgPortalReads;
pub use runs::PgRunCommands;
pub use sqlx::PgPool;
use sqlx::{Row, postgres::PgRow};
pub use tasks::{PgTaskBoard, PgTaskIntakeStore};
pub use webhooks::PgWebhookLedger;

fn encode_hex(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.as_ref().len() * 2);
    for byte in bytes.as_ref() {
        write!(&mut result, "{byte:02x}").expect("writing to a string cannot fail");
    }
    result
}
macro_rules! query {
    ($name:literal) => {
        include_str!(concat!("../queries/artifacts/", $name, ".sql"))
    };
}
macro_rules! adapter {
    ($name:ident) => {
        pub struct $name {
            pool: PgPool,
        }
        impl $name {
            pub fn new(pool: PgPool) -> Self {
                Self { pool }
            }
        }
    };
}
/// Storage step of [`PgArtifactCatalog::insert`] that a test makes fail.
#[cfg(feature = "testing")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadFailpoint {
    /// The object is already stored and the transaction has not begun.
    AfterRename,
    /// The row and its history event are written and not yet committed.
    BeforeInsertCommit,
}

pub struct PgArtifactCatalog {
    pool: PgPool,
    #[cfg(feature = "testing")]
    failpoint: Option<UploadFailpoint>,
}
impl PgArtifactCatalog {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            #[cfg(feature = "testing")]
            failpoint: None,
        }
    }
    #[cfg(feature = "testing")]
    pub fn with_failpoint(pool: PgPool, at: UploadFailpoint) -> Self {
        Self {
            pool,
            failpoint: Some(at),
        }
    }
}
adapter!(PgAttemptDirectory);
adapter!(PgRunDirectory);
fn view(row: &PgRow) -> Result<ArtifactView, sqlx::Error> {
    Ok(ArtifactView {
        id: ArtifactId::from_uuid(row.try_get("id")?),
        project_id: ProjectId::from_uuid(row.try_get("project_id")?),
        run_id: RunId::from_uuid(row.try_get("run_id")?),
        step_id: row
            .try_get::<Option<uuid::Uuid>, _>("step_id")?
            .map(StepId::from_uuid),
        attempt_id: row
            .try_get::<Option<uuid::Uuid>, _>("attempt_id")?
            .map(AttemptId::from_uuid),
        name: row.try_get("name")?,
        media_type: row.try_get("media_type")?,
        size_bytes: row.try_get("size_bytes")?,
        sha256: encode_hex(row.try_get::<Vec<u8>, _>("sha256")?),
        created_at: row.try_get("created_at")?,
    })
}
#[async_trait]
impl ArtifactCatalog for PgArtifactCatalog {
    async fn check_scope(&self, m: &NewArtifact) -> Result<(), CatalogError> {
        let run: Option<i32> = sqlx::query_scalar(query!("run"))
            .bind(m.run_id.as_uuid())
            .bind(m.project_id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(CatalogError::new)?;
        if run.is_none() {
            return Err(CatalogError::RunNotFound);
        }
        if let Some(id) = m.step_id {
            let found: Option<i32> = sqlx::query_scalar(query!("step"))
                .bind(id.as_uuid())
                .bind(m.project_id.as_uuid())
                .bind(m.run_id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(CatalogError::new)?;
            if found.is_none() {
                return Err(CatalogError::RunNotFound);
            }
        }
        if let Some(id) = m.attempt_id {
            let found: Option<i32> = sqlx::query_scalar(query!("attempt_scope"))
                .bind(id.as_uuid())
                .bind(m.project_id.as_uuid())
                .bind(m.run_id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(CatalogError::new)?;
            if found.is_none() {
                return Err(CatalogError::RunNotFound);
            }
        }
        Ok(())
    }
    async fn insert(
        &self,
        m: &NewArtifact,
        id: ArtifactId,
        key: &StorageKey,
        object: &StoredObject,
        now: DateTime<Utc>,
    ) -> Result<ArtifactView, CatalogError> {
        #[cfg(feature = "testing")]
        if self.failpoint == Some(UploadFailpoint::AfterRename) {
            return Err(CatalogError::Injected);
        }
        let size = i64::try_from(object.size).map_err(CatalogError::new)?;
        let mut tx = self.pool.begin().await.map_err(CatalogError::new)?;
        let row = sqlx::query(query!("insert"))
            .bind(id.as_uuid())
            .bind(m.project_id.as_uuid())
            .bind(m.run_id.as_uuid())
            .bind(m.step_id.map(|x| x.as_uuid()))
            .bind(m.attempt_id.map(|x| x.as_uuid()))
            .bind(&m.name)
            .bind(&m.media_type)
            .bind(size)
            .bind(object.sha256.as_slice())
            .bind(key.as_str())
            .bind(m.created_by.as_history_string())
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(CatalogError::new)?;
        sqlx::query(query!("history")).bind(uuid::Uuid::now_v7()).bind(m.project_id.as_uuid()).bind(m.run_id.as_uuid()).bind(m.step_id.map(|x| x.as_uuid())).bind(m.attempt_id.map(|x| x.as_uuid())).bind(m.created_by.as_history_string()).bind(serde_json::json!({"schema_version":1,"artifact_id":id,"size_bytes":size,"sha256":encode_hex(object.sha256)})).bind(now).execute(&mut *tx).await.map_err(CatalogError::new)?;
        #[cfg(feature = "testing")]
        if self.failpoint == Some(UploadFailpoint::BeforeInsertCommit) {
            return Err(CatalogError::Injected);
        }
        tx.commit().await.map_err(CatalogError::new)?;
        view(&row).map_err(CatalogError::new)
    }
    async fn find(
        &self,
        project: ProjectId,
        artifact: ArtifactId,
    ) -> Result<Option<(ArtifactView, StorageKey)>, CatalogError> {
        let row = sqlx::query(query!("find"))
            .bind(artifact.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(CatalogError::new)?;
        row.map(|r| {
            let key: String = r.try_get("storage_key").map_err(CatalogError::new)?;
            let key = StorageKey::parse(&key)
                .map_err(|e| CatalogError::new(sqlx::Error::Decode(Box::new(e))))?;
            Ok((view(&r).map_err(CatalogError::new)?, key))
        })
        .transpose()
    }
    async fn list_for_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<ArtifactView>, CatalogError> {
        let rows = sqlx::query(query!("list"))
            .bind(project.as_uuid())
            .bind(run.as_uuid())
            .fetch_all(&self.pool)
            .await
            .map_err(CatalogError::new)?;
        rows.iter()
            .map(|r| view(r).map_err(CatalogError::new))
            .collect()
    }
}
#[async_trait]
impl AttemptDirectory for PgAttemptDirectory {
    async fn find(&self, attempt: AttemptId) -> Result<Option<AttemptRecord>, CatalogError> {
        let row = sqlx::query(query!("attempt"))
            .bind(attempt.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(CatalogError::new)?;
        row.map(|r| -> Result<_, sqlx::Error> {
            Ok(AttemptRecord {
                project_id: ProjectId::from_uuid(r.try_get("project_id")?),
                run_id: RunId::from_uuid(r.try_get("run_id")?),
                step_id: StepId::from_uuid(r.try_get("step_id")?),
                fencing_token: r.try_get("fencing_token")?,
                status: r.try_get("status")?,
                attempt_fencing_token: r.try_get("attempt_fencing_token")?,
                attempt_status: r.try_get("attempt_status")?,
            })
        })
        .transpose()
        .map_err(CatalogError::new)
    }
}
#[async_trait]
impl RunDirectory for PgRunDirectory {
    async fn exists(&self, project: ProjectId, run: RunId) -> Result<bool, CatalogError> {
        sqlx::query_scalar(query!("exists"))
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .fetch_one(&self.pool)
            .await
            .map_err(CatalogError::new)
    }
}
