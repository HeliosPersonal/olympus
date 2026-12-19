//! Reusable contract suite for any [`ArtifactStore`] (used by T8 and T9).

use bytes::Bytes;
use futures::{StreamExt, stream};
use sha2::{Digest, Sha256};

use super::key::StorageKey;
use super::store::{ArtifactStore, ByteStream, PutLimits, StoreError};
use crate::ids::{ArtifactId, ProjectId, new_id};

fn body(chunks: &[&'static [u8]]) -> ByteStream {
    let items: Vec<Result<Bytes, std::io::Error>> =
        chunks.iter().map(|c| Ok(Bytes::from_static(c))).collect();
    Box::pin(stream::iter(items))
}

fn limits(max_bytes: u64) -> PutLimits {
    PutLimits {
        max_bytes,
        expected_sha256: None,
    }
}

fn fresh_key() -> StorageKey {
    StorageKey::new(ProjectId(new_id()), ArtifactId(new_id()))
}

async fn read_all(store: &dyn ArtifactStore, key: &StorageKey) -> Vec<u8> {
    let mut object = store.get(key).await.expect("get");
    let mut out = Vec::new();
    while let Some(chunk) = object.stream.next().await {
        out.extend_from_slice(&chunk.expect("chunk"));
    }
    assert_eq!(object.size, out.len() as u64);
    out
}

/// Runs the behaviour every artifact store must provide. Panics on violation.
pub async fn contract_suite(store: &dyn ArtifactStore) {
    let key = fresh_key();
    assert!(store.head(&key).await.expect("head").is_none());
    assert!(matches!(store.get(&key).await, Err(StoreError::NotFound)));

    let stored = store
        .put(&key, body(&[b"hel", b"lo"]), limits(100))
        .await
        .expect("put");
    let digest: [u8; 32] = Sha256::digest(b"hello").into();
    assert_eq!((stored.size, stored.sha256), (5, digest));
    assert_eq!(store.head(&key).await.expect("head"), Some(stored));
    assert_eq!(read_all(store, &key).await, b"hello");

    let again = store.put(&key, body(&[b"other"]), limits(100)).await;
    assert!(matches!(again, Err(StoreError::AlreadyExists)));
    assert_eq!(read_all(store, &key).await, b"hello");

    let big = fresh_key();
    let result = store.put(&big, body(&[b"12345", b"6"]), limits(5)).await;
    assert!(matches!(result, Err(StoreError::TooLarge { limit: 5 })));
    assert!(store.head(&big).await.expect("head").is_none());

    let bad = fresh_key();
    let wrong = PutLimits {
        max_bytes: 100,
        expected_sha256: Some([0u8; 32]),
    };
    let result = store.put(&bad, body(&[b"data"]), wrong).await;
    assert!(matches!(result, Err(StoreError::ChecksumMismatch)));
    assert!(store.head(&bad).await.expect("head").is_none());

    store.delete(&key).await.expect("delete");
    store.delete(&key).await.expect("idempotent delete");
    assert!(store.head(&key).await.expect("head").is_none());
    assert!(matches!(store.get(&key).await, Err(StoreError::NotFound)));
}
