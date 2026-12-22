//! Copy by stable key, parity verification and the read router (T9, ARCH-05).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use async_trait::async_trait;
use futures::{StreamExt, stream};
use sqlx::{PgPool, Row};

use crate::ids::{ArtifactId, ProjectId};
use olympus_app::artifacts::ArtifactError;
use olympus_app::artifacts::store::{
    ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject,
};
use olympus_domain::artifacts::key::StorageKey;

#[derive(Clone, Debug)]
pub struct ArtifactRecord {
    pub artifact_id: ArtifactId,
    pub project_id: ProjectId,
    pub key: StorageKey,
    pub size_bytes: i64,
    pub sha256: [u8; 32],
}

impl ArtifactRecord {
    fn matches(&self, object: &StoredObject) -> bool {
        i64::try_from(object.size).is_ok_and(|size| size == self.size_bytes)
            && object.sha256 == self.sha256
    }
}

/// The `artifact` table is the source of truth for key, size and checksum.
pub async fn list_records(pool: &PgPool) -> Result<Vec<ArtifactRecord>, ArtifactError> {
    let rows = sqlx::query(
        "SELECT id, project_id, storage_key, size_bytes, sha256 \
         FROM olympus.artifact ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| ArtifactError::Database(olympus_app::artifacts::CatalogError::new(error)))?;
    rows.iter()
        .map(|row| {
            let storage_key: String = row.try_get("storage_key")?;
            let key =
                StorageKey::parse(&storage_key).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
            let digest: Vec<u8> = row.try_get("sha256")?;
            let sha256: [u8; 32] = digest
                .try_into()
                .map_err(|_| sqlx::Error::Decode("artifact sha256 must be 32 bytes".into()))?;
            Ok(ArtifactRecord {
                artifact_id: ArtifactId(row.try_get("id")?),
                project_id: ProjectId(row.try_get("project_id")?),
                key,
                size_bytes: row.try_get("size_bytes")?,
                sha256,
            })
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()
        .map_err(|error| ArtifactError::Database(olympus_app::artifacts::CatalogError::new(error)))
}

#[derive(Debug)]
pub struct CopyReport {
    pub copied: usize,
    pub skipped_identical: usize,
    pub failed: Vec<(StorageKey, String)>,
}

enum CopyOutcome {
    Copied,
    Skipped,
    Failed(StorageKey, String),
}

async fn copy_one(
    record: &ArtifactRecord,
    source: &dyn ArtifactStore,
    destination: &dyn ArtifactStore,
) -> Result<bool, StoreError> {
    match destination.head(&record.key).await? {
        Some(existing) if record.matches(&existing) => return Ok(false),
        Some(_) => destination.delete(&record.key).await?,
        None => {}
    }
    let max_bytes = u64::try_from(record.size_bytes).map_err(|_| {
        StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "artifact row has a negative size_bytes",
        ))
    })?;
    let object = source.get(&record.key).await?;
    let limits = PutLimits {
        max_bytes,
        expected_sha256: Some(record.sha256),
    };
    destination.put(&record.key, object.stream, limits).await?;
    Ok(true)
}

/// Copies every recorded object that the destination lacks or holds with different bytes.
/// Never modifies the source. Errs only on a database error.
pub async fn copy_missing(
    pool: &PgPool,
    source: &dyn ArtifactStore,
    destination: &dyn ArtifactStore,
) -> Result<CopyReport, ArtifactError> {
    let records = list_records(pool).await?;
    let outcomes: Vec<CopyOutcome> = stream::iter(records.iter())
        .map(|record| async move {
            match copy_one(record, source, destination).await {
                Ok(true) => CopyOutcome::Copied,
                Ok(false) => CopyOutcome::Skipped,
                Err(error) => CopyOutcome::Failed(record.key.clone(), error.to_string()),
            }
        })
        .buffer_unordered(4)
        .collect()
        .await;

    let mut report = CopyReport {
        copied: 0,
        skipped_identical: 0,
        failed: Vec::new(),
    };
    for outcome in outcomes {
        match outcome {
            CopyOutcome::Copied => report.copied += 1,
            CopyOutcome::Skipped => report.skipped_identical += 1,
            CopyOutcome::Failed(key, text) => report.failed.push((key, text)),
        }
    }
    report.failed.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    Ok(report)
}

#[derive(Clone, Debug)]
pub struct ParityReport {
    pub total: usize,
    pub matching: usize,
    pub missing: Vec<StorageKey>,
    pub corrupted: Vec<StorageKey>,
}

impl ParityReport {
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty() && self.corrupted.is_empty() && self.matching == self.total
    }
}

/// Checks every recorded object on the destination against the row's size and SHA-256.
pub async fn verify_parity(
    pool: &PgPool,
    destination: &dyn ArtifactStore,
) -> Result<ParityReport, ArtifactError> {
    let records = list_records(pool).await?;
    let mut report = ParityReport {
        total: records.len(),
        matching: 0,
        missing: Vec::new(),
        corrupted: Vec::new(),
    };
    for record in &records {
        match destination.head(&record.key).await? {
            None => report.missing.push(record.key.clone()),
            Some(object) if record.matches(&object) => report.matching += 1,
            Some(_) => report.corrupted.push(record.key.clone()),
        }
    }
    report.missing.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    report.corrupted.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(report)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadSide {
    Source,
    Destination,
}

#[derive(Debug)]
pub enum SwitchError {
    ParityNotReached(ParityReport),
    Artifact(ArtifactError),
}

impl std::fmt::Display for SwitchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ParityNotReached(_) => write!(f, "parity not reached"),
            Self::Artifact(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for SwitchError {}

const SOURCE: u8 = 0;
const DESTINATION: u8 = 1;

/// Reads follow the active side; writes and deletes always go to the source.
///
/// This is a test fixture for proving parity, not a production cutover design:
/// an artifact uploaded after the switch, or between `verify_parity` and the
/// flip, is not readable through the destination until it is copied.
pub struct ReadRouter {
    source: Arc<dyn ArtifactStore>,
    destination: Arc<dyn ArtifactStore>,
    side: AtomicU8,
}

impl ReadRouter {
    pub fn new(source: Arc<dyn ArtifactStore>, destination: Arc<dyn ArtifactStore>) -> ReadRouter {
        ReadRouter {
            source,
            destination,
            side: AtomicU8::new(SOURCE),
        }
    }

    pub fn side(&self) -> ReadSide {
        if self.side.load(Ordering::SeqCst) == DESTINATION {
            ReadSide::Destination
        } else {
            ReadSide::Source
        }
    }

    /// Verifies parity at call time and flips reads only when it is complete.
    pub async fn switch_to_destination(&self, pool: &PgPool) -> Result<ParityReport, SwitchError> {
        let report = verify_parity(pool, &*self.destination)
            .await
            .map_err(SwitchError::Artifact)?;
        if !report.is_complete() {
            return Err(SwitchError::ParityNotReached(report));
        }
        self.side.store(DESTINATION, Ordering::SeqCst);
        Ok(report)
    }

    /// Rollback.
    pub fn switch_to_source(&self) {
        self.side.store(SOURCE, Ordering::SeqCst);
    }

    fn active(&self) -> &dyn ArtifactStore {
        match self.side() {
            ReadSide::Source => &*self.source,
            ReadSide::Destination => &*self.destination,
        }
    }
}

#[async_trait]
impl ArtifactStore for ReadRouter {
    async fn put(
        &self,
        key: &StorageKey,
        body: ByteStream,
        limits: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        self.source.put(key, body, limits).await
    }

    async fn get(&self, key: &StorageKey) -> Result<ObjectStream, StoreError> {
        self.active().get(key).await
    }

    async fn head(&self, key: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        self.active().head(key).await
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StoreError> {
        self.source.delete(key).await
    }
}
