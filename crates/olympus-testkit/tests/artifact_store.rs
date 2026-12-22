//! Filesystem-only tests for the artifact store contract and the PVC store (T8, AC-08).

use std::path::Path;

use bytes::Bytes;
use futures::{StreamExt, stream};
use olympus_app::{
    artifacts::store::ArtifactStore, artifacts::store::ByteStream, artifacts::store::PutLimits,
    artifacts::store::StoreError,
};
use olympus_blobstore::PvcStore;
use olympus_domain::artifacts::key::StorageKey;
use olympus_domain::{ids::ArtifactId, ids::ProjectId};
use olympus_testkit::artifact_contract::contract_suite;
use olympus_testkit::new_id;
use sha2::{Digest, Sha256};

fn key() -> StorageKey {
    StorageKey::new(ProjectId(new_id()), ArtifactId(new_id()))
}

fn body(chunks: Vec<&'static [u8]>) -> ByteStream {
    Box::pin(stream::iter(
        chunks
            .into_iter()
            .map(|c| Ok::<_, std::io::Error>(Bytes::from_static(c))),
    ))
}

fn limits(max: u64) -> PutLimits {
    PutLimits {
        max_bytes: max,
        expected_sha256: None,
    }
}

fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current).expect("read directory") {
            let path = entry.expect("directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

async fn open_store(dir: &tempfile::TempDir) -> PvcStore {
    PvcStore::open(dir.path().to_path_buf())
        .await
        .expect("open store")
}

#[tokio::test]
async fn pvc_store_contract_suite() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    contract_suite(&store).await;
}

#[test]
fn storage_key_parse_rejects_dot_segments() {
    let project = new_id();
    let artifact = new_id();
    let good = format!("projects/{project}/artifacts/{artifact}");
    assert_eq!(StorageKey::parse(&good).expect("valid key").as_str(), good);
    assert_eq!(
        StorageKey::new(ProjectId(project), ArtifactId(artifact)).as_str(),
        good
    );
    for bad in [
        "".to_string(),
        "..".to_string(),
        format!("projects/../artifacts/{artifact}"),
        format!("projects/{project}/artifacts/.."),
        format!("projects/{project}/artifacts/{artifact}/"),
        format!("projects/{project}/artifacts/{artifact}/extra"),
        format!("/projects/{project}/artifacts/{artifact}"),
        format!("projects/{project}/../artifacts/{artifact}"),
        format!("projects/{project}/artifacts/{artifact}\0"),
        format!("projects/{project}\\artifacts\\{artifact}"),
        "projects/................................../artifacts/.................................."
            .to_string(),
        format!("projects/{project}/artifacts/{}", "..".repeat(18)),
    ] {
        assert!(StorageKey::parse(&bad).is_err(), "accepted {bad:?}");
    }
}

#[tokio::test]
async fn objects_land_at_root_objects_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    store
        .put(&key, body(vec![b"hello"]), limits(100))
        .await
        .expect("put");
    let path = dir.path().join("objects").join(key.as_str());
    assert_eq!(std::fs::read(&path).expect("object file"), b"hello");
    assert!(files_under(&dir.path().join("tmp")).is_empty());
}

#[tokio::test]
async fn too_large_removes_tmp_and_exposes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    let result = store
        .put(&key, body(vec![b"1234", b"5678"]), limits(5))
        .await;
    assert!(
        matches!(result, Err(StoreError::TooLarge { limit: 5 })),
        "{result:?}"
    );
    assert!(files_under(&dir.path().join("tmp")).is_empty());
    assert!(files_under(&dir.path().join("objects")).is_empty());
    assert!(store.head(&key).await.expect("head").is_none());
}

#[tokio::test]
async fn checksum_mismatch_removes_tmp_and_exposes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    let result = store
        .put(
            &key,
            body(vec![b"data"]),
            PutLimits {
                max_bytes: 100,
                expected_sha256: Some(digest(b"other")),
            },
        )
        .await;
    assert!(
        matches!(result, Err(StoreError::ChecksumMismatch)),
        "{result:?}"
    );
    assert!(files_under(&dir.path().join("tmp")).is_empty());
    assert!(files_under(&dir.path().join("objects")).is_empty());
    assert!(store.head(&key).await.expect("head").is_none());
}

#[tokio::test]
async fn matching_checksum_is_accepted() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    let stored = store
        .put(
            &key,
            body(vec![b"da", b"ta"]),
            PutLimits {
                max_bytes: 100,
                expected_sha256: Some(digest(b"data")),
            },
        )
        .await
        .expect("put");
    assert_eq!(stored.size, 4);
    assert_eq!(stored.sha256, digest(b"data"));
}

#[tokio::test]
async fn stream_error_removes_tmp_and_exposes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    let broken: ByteStream = Box::pin(stream::iter(vec![
        Ok(Bytes::from_static(b"partial")),
        Err(std::io::Error::other("connection reset")),
    ]));
    let result = store.put(&key, broken, limits(100)).await;
    assert!(matches!(result, Err(StoreError::Io(_))), "{result:?}");
    assert!(files_under(&dir.path().join("tmp")).is_empty());
    assert!(files_under(&dir.path().join("objects")).is_empty());
    assert!(store.head(&key).await.expect("head").is_none());
}

#[tokio::test]
async fn dropped_put_removes_tmp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    let pending: ByteStream =
        Box::pin(stream::iter(vec![Ok(Bytes::from_static(b"partial"))]).chain(stream::pending()));
    let outcome = tokio::time::timeout(
        std::time::Duration::from_millis(200),
        store.put(&key, pending, limits(100)),
    )
    .await;
    assert!(outcome.is_err(), "put must still be waiting for the stream");
    assert!(files_under(&dir.path().join("tmp")).is_empty());
    assert!(files_under(&dir.path().join("objects")).is_empty());
}

#[tokio::test]
async fn head_recomputes_checksum_from_stored_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    store
        .put(&key, body(vec![b"original"]), limits(100))
        .await
        .expect("put");
    let path = dir.path().join("objects").join(key.as_str());
    std::fs::write(&path, b"tampered!").expect("tamper");
    let head = store.head(&key).await.expect("head").expect("present");
    assert_eq!(head.size, 9);
    assert_eq!(head.sha256, digest(b"tampered!"));
}

#[tokio::test]
async fn existing_key_is_never_overwritten() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_store(&dir).await;
    let key = key();
    store
        .put(&key, body(vec![b"first"]), limits(100))
        .await
        .expect("put");
    let again = store.put(&key, body(vec![b"second"]), limits(100)).await;
    assert!(matches!(again, Err(StoreError::AlreadyExists)), "{again:?}");
    let mut object = store.get(&key).await.expect("get");
    let mut bytes = Vec::new();
    while let Some(chunk) = object.stream.next().await {
        bytes.extend_from_slice(&chunk.expect("chunk"));
    }
    assert_eq!(bytes, b"first");
    assert!(files_under(&dir.path().join("tmp")).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn store_rejects_symlink_escape() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("secret"), b"secret").expect("write secret");
    let store = open_store(&dir).await;
    let key = key();
    let path = dir.path().join("objects").join(key.as_str());
    std::fs::create_dir_all(path.parent().expect("parent")).expect("parents");
    std::os::unix::fs::symlink(outside.path().join("secret"), &path).expect("symlink");
    assert!(
        store.get(&key).await.is_err(),
        "symlink must not be followed"
    );
}
