pub mod config;

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use futures::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

use olympus_app::artifacts::store::{
    ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject,
};
use olympus_domain::artifacts::key::{OBJECTS_DIR, StorageKey};

/// Artifact store on a local (PVC) directory: `<root>/objects/<key>` and `<root>/tmp`.
#[derive(Debug)]
pub struct PvcStore {
    objects: PathBuf,
    tmp: PathBuf,
}

/// Removes the temporary file unless disarmed (covers errors and dropped futures).
struct TmpGuard(Option<PathBuf>);

impl TmpGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TmpGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn io_other(message: &str) -> StoreError {
    StoreError::Io(std::io::Error::other(message.to_string()))
}

impl PvcStore {
    pub async fn open(root: PathBuf) -> Result<PvcStore, StoreError> {
        let objects = root.join(OBJECTS_DIR);
        let tmp = root.join("tmp");
        tokio::fs::create_dir_all(&objects).await?;
        tokio::fs::create_dir_all(&tmp).await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let a = tokio::fs::metadata(&objects).await?.dev();
            let b = tokio::fs::metadata(&tmp).await?.dev();
            if a != b {
                return Err(io_other("objects and tmp must be on the same filesystem"));
            }
        }
        let objects = tokio::fs::canonicalize(&objects).await?;
        let tmp = tokio::fs::canonicalize(&tmp).await?;
        Ok(PvcStore { objects, tmp })
    }

    fn path(&self, key: &StorageKey) -> PathBuf {
        self.objects.join(key.as_str())
    }

    /// Resolves an existing object without following symlinks out of `objects/`.
    async fn resolve(&self, key: &StorageKey) -> Result<PathBuf, StoreError> {
        let path = self.path(key);
        let meta = match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(StoreError::NotFound),
            Err(e) => return Err(e.into()),
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(io_other("object is not a regular file"));
        }
        let real = tokio::fs::canonicalize(&path).await?;
        if real != path {
            return Err(io_other("object path escapes the store"));
        }
        Ok(path)
    }
}

async fn sync_dir(dir: &Path) -> std::io::Result<()> {
    tokio::fs::File::open(dir).await?.sync_all().await
}

async fn write_body(
    file: &mut tokio::fs::File,
    mut body: ByteStream,
    limits: &PutLimits,
) -> Result<StoredObject, StoreError> {
    let mut hasher = Sha256::new();
    let mut size: u64 = 0;
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        size += chunk.len() as u64;
        if size > limits.max_bytes {
            return Err(StoreError::TooLarge {
                limit: limits.max_bytes,
            });
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    let sha256: [u8; 32] = hasher.finalize().into();
    if limits.expected_sha256.is_some_and(|want| want != sha256) {
        return Err(StoreError::ChecksumMismatch);
    }
    file.flush().await?;
    file.sync_all().await?;
    Ok(StoredObject { size, sha256 })
}

#[async_trait]
impl ArtifactStore for PvcStore {
    async fn put(
        &self,
        key: &StorageKey,
        body: ByteStream,
        limits: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        let tmp_path = self.tmp.join(format!("{}.part", uuid::Uuid::now_v7()));
        let mut guard = TmpGuard(Some(tmp_path.clone()));
        let mut file = tokio::fs::File::create(&tmp_path).await?;
        let stored = write_body(&mut file, body, &limits).await?;
        drop(file);

        let dest = self.path(key);
        let parent = dest.parent().ok_or_else(|| io_other("key has no parent"))?;
        tokio::fs::create_dir_all(parent).await?;
        // hard_link fails when the destination exists, so a key is never overwritten.
        match tokio::fs::hard_link(&tmp_path, &dest).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(StoreError::AlreadyExists);
            }
            Err(e) => return Err(e.into()),
        }
        tokio::fs::remove_file(&tmp_path).await?;
        guard.disarm();
        sync_dir(parent).await?;
        Ok(stored)
    }

    async fn get(&self, key: &StorageKey) -> Result<ObjectStream, StoreError> {
        let path = self.resolve(key).await?;
        let file = tokio::fs::File::open(&path).await?;
        let size = file.metadata().await?.len();
        Ok(ObjectStream {
            size,
            stream: Box::pin(ReaderStream::new(file)),
        })
    }

    async fn head(&self, key: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        let path = match self.resolve(key).await {
            Ok(path) => path,
            Err(StoreError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut file = tokio::fs::File::open(&path).await?;
        let mut hasher = Sha256::new();
        let mut size: u64 = 0;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            size += n as u64;
            hasher.update(&buf[..n]);
        }
        Ok(Some(StoredObject {
            size,
            sha256: hasher.finalize().into(),
        }))
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StoreError> {
        match tokio::fs::remove_file(self.path(key)).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
