use std::pin::Pin;

use async_trait::async_trait;
use bytes::Bytes;
use futures::Stream;

use olympus_domain::artifacts::key::StorageKey;

pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes, std::io::Error>> + Send>>;

#[derive(Clone, Debug)]
pub struct PutLimits {
    pub max_bytes: u64,
    pub expected_sha256: Option<[u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredObject {
    pub size: u64,
    pub sha256: [u8; 32],
}

pub struct ObjectStream {
    pub size: u64,
    pub stream: ByteStream,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("object exceeds the limit of {limit} bytes")]
    TooLarge { limit: u64 },
    #[error("checksum mismatch")]
    ChecksumMismatch,
    #[error("object not found")]
    NotFound,
    #[error("object already exists")]
    AlreadyExists,
    #[error("storage i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[async_trait]
pub trait ArtifactStore: Send + Sync {
    /// Never exposes a partial object under `key`.
    async fn put(
        &self,
        key: &StorageKey,
        body: ByteStream,
        limits: PutLimits,
    ) -> Result<StoredObject, StoreError>;
    async fn get(&self, key: &StorageKey) -> Result<ObjectStream, StoreError>;
    /// Recomputes the checksum from the stored bytes.
    async fn head(&self, key: &StorageKey) -> Result<Option<StoredObject>, StoreError>;
    /// Idempotent.
    async fn delete(&self, key: &StorageKey) -> Result<(), StoreError>;
}
