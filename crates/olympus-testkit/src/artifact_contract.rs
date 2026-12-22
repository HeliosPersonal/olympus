//! Reusable contract suite for any [`ArtifactStore`] (used by T8 and T9).

use bytes::Bytes;
use futures::{StreamExt, stream};
use sha2::{Digest, Sha256};

use crate::ids::{ArtifactId, ProjectId, new_id};
use olympus_app::artifacts::store::{ArtifactStore, ByteStream, PutLimits, StoreError};
use olympus_domain::artifacts::key::StorageKey;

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

const AZURITE_UP: &str = "docker compose -f tests/fixtures/azurite/compose.yaml up -d --wait";
const AZURITE_LOCAL_URL: &str = "http://127.0.0.1:55100/devstoreaccount1";

/// Validates the Azurite endpoint: it must be set and point to a local emulator.
pub fn azurite_url_from(value: Option<&str>) -> Result<String, String> {
    let value = value.map(str::trim).filter(|v| !v.is_empty()).ok_or_else(|| {
        format!(
            "OLYMPUS_TEST_AZURITE_URL is not set. Blob compatibility tests need Azurite: run '{AZURITE_UP}' and export OLYMPUS_TEST_AZURITE_URL={AZURITE_LOCAL_URL}"
        )
    })?;
    let host = url::Url::parse(value)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    if matches!(host.as_str(), "127.0.0.1" | "localhost" | "azurite") {
        Ok(value.to_string())
    } else {
        Err(format!(
            "OLYMPUS_TEST_AZURITE_URL must point to a local Azurite; refusing '{host}'"
        ))
    }
}

/// Reads `OLYMPUS_TEST_AZURITE_URL` and panics with an actionable message when it is unusable.
// reason: test harness boundary until T10
#[allow(clippy::disallowed_methods)]
pub fn require_azurite_url() -> String {
    match azurite_url_from(std::env::var("OLYMPUS_TEST_AZURITE_URL").ok().as_deref()) {
        Ok(url) => url,
        Err(message) => panic!("{message}"),
    }
}
