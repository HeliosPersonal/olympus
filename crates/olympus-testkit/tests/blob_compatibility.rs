//! Acceptance tests for Azure Blob compatibility and the copy/read-switch rules (T9, AC-09).
//!
//! Database tests use `TestDb::fresh()` and a `tempfile` directory for the PVC store. Azurite
//! tests use `require_azurite_url()`, which panics when `OLYMPUS_TEST_AZURITE_URL` is missing.
//! None of these tests is ignored, and none returns early or skips.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{Duration, TimeZone, Utc};
use futures::{StreamExt, stream};
use olympus_app::{
    artifacts::NewArtifact, artifacts::store::ArtifactStore, artifacts::store::ByteStream,
    artifacts::store::ObjectStream, artifacts::store::PutLimits, artifacts::store::StoreError,
    artifacts::store::StoredObject,
};
use olympus_blobstore::PvcStore;
use olympus_domain::artifacts::key::StorageKey;
use olympus_domain::domain::actor::Actor;
use olympus_domain::{ids::ProjectId, ids::RunId};
use olympus_postgres::{
    artifact_migration::ReadRouter, artifact_migration::ReadSide, artifact_migration::SwitchError,
    artifact_migration::copy_missing, artifact_migration::list_records,
    artifact_migration::verify_parity,
};
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps};
use olympus_testkit::{
    artifact_contract::azurite_url_from, artifact_contract::contract_suite,
    artifact_contract::require_azurite_url, artifact_service::upload, azurite::AzuriteStore,
};
use sqlx::Row;

/// Seed set: five artifacts of 0, 1, 1 024, 1 048 576 and 5 242 880 bytes.
const SEED_SIZES: [usize; 5] = [0, 1, 1_024, 1_048_576, 5_242_880];
/// Index of the seed artifact used by the single-object fault tests (1 024 bytes).
const TARGET: usize = 2;
const MAX_OBJECT_BYTES: u64 = 8 * 1024 * 1024;
const UP_COMMAND: &str = "docker compose -f tests/fixtures/azurite/compose.yaml up -d --wait";

struct Seeded {
    key: StorageKey,
    bytes: Vec<u8>,
}

fn pattern(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn body(data: Vec<u8>) -> ByteStream {
    Box::pin(stream::iter(vec![Ok::<Bytes, std::io::Error>(
        Bytes::from(data),
    )]))
}

fn limits() -> PutLimits {
    PutLimits {
        max_bytes: MAX_OBJECT_BYTES,
        expected_sha256: None,
    }
}

async fn open_pvc(dir: &tempfile::TempDir) -> Arc<PvcStore> {
    Arc::new(
        PvcStore::open(dir.path().to_path_buf())
            .await
            .expect("open PVC store"),
    )
}

async fn azurite() -> Arc<AzuriteStore> {
    Arc::new(
        AzuriteStore::unique(&require_azurite_url())
            .await
            .expect("create Azurite test container"),
    )
}

async fn read_all(store: &dyn ArtifactStore, key: &StorageKey) -> Vec<u8> {
    let mut object: ObjectStream = store.get(key).await.expect("get object");
    let mut out = Vec::new();
    while let Some(chunk) = object.stream.next().await {
        out.extend_from_slice(&chunk.expect("object chunk"));
    }
    out
}

/// Uploads the five seed artifacts through the service, as the application does.
async fn seed(db: &TestDb, source: &PvcStore) -> Vec<Seeded> {
    let now = Utc
        .with_ymd_and_hms(2026, 12, 1, 0, 0, 0)
        .single()
        .expect("fixed test timestamp");
    let step = insert_ready_steps(db, 1, now).await[0];
    let row = sqlx::query("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
        .bind(step.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("step row for run scope");
    let project = ProjectId(row.get("project_id"));
    let run = RunId(row.get("run_id"));
    let clock = ManualClock::new(now);

    let mut seeded = Vec::with_capacity(SEED_SIZES.len());
    for (index, size) in SEED_SIZES.iter().enumerate() {
        clock.advance(Duration::seconds(1));
        let bytes = pattern(*size);
        let meta = NewArtifact {
            project_id: project,
            run_id: run,
            step_id: None,
            attempt_id: None,
            name: format!("seed-{index}.bin"),
            media_type: "application/octet-stream".into(),
            created_by: Actor::System,
        };
        let view = upload(&db.app, source, &clock, meta, body(bytes.clone()), limits())
            .await
            .expect("seed upload");
        seeded.push(Seeded {
            key: StorageKey::new(view.project_id, view.id),
            bytes,
        });
    }
    seeded
}

#[tokio::test]
async fn pvc_store_passes_contract_suite() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = open_pvc(&dir).await;
    contract_suite(&*store).await;
}

#[tokio::test]
async fn azurite_store_passes_contract_suite() {
    let store = azurite().await;
    contract_suite(&*store).await;
    store
        .drop_container()
        .await
        .expect("drop Azurite container");
}

#[tokio::test]
async fn same_key_round_trip_on_both_stores() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    let seeded = seed(&db, &source).await;
    let destination = azurite().await;

    let records = list_records(&db.app).await.expect("list records");
    assert_eq!(records.len(), 5, "seed set must be five records");
    copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("copy missing");

    let mut equal = 0usize;
    for item in &seeded {
        let record = records
            .iter()
            .find(|r| r.key.as_str() == item.key.as_str())
            .expect("row for seeded key");
        let from_source = read_all(&*source, &item.key).await;
        let from_destination = read_all(&*destination, &item.key).await;
        assert_eq!(
            from_source,
            item.bytes,
            "source bytes for {}",
            item.key.as_str()
        );
        assert_eq!(
            from_destination,
            item.bytes,
            "destination bytes for {}",
            item.key.as_str()
        );
        let source_head = source
            .head(&item.key)
            .await
            .expect("source head")
            .expect("source object present");
        let destination_head = destination
            .head(&item.key)
            .await
            .expect("destination head")
            .expect("destination object present");
        assert_eq!(source_head.sha256, record.sha256);
        assert_eq!(destination_head.sha256, record.sha256);
        equal += 1;
    }
    assert_eq!(
        equal, 5,
        "same key must address the same bytes on both stores"
    );
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

#[tokio::test]
async fn copy_missing_reaches_parity() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    seed(&db, &source).await;
    let destination = azurite().await;

    let first = copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("first copy");
    assert_eq!(first.copied, 5);
    assert_eq!(first.skipped_identical, 0);
    assert_eq!(first.failed.len(), 0, "no copy may fail");

    let parity = verify_parity(&db.app, &*destination)
        .await
        .expect("verify parity");
    assert!(
        parity.is_complete(),
        "parity must be complete after the copy"
    );
    assert_eq!(parity.total, 5);
    assert_eq!(parity.matching, 5);

    let second = copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("second copy");
    assert_eq!(second.copied, 0);
    assert_eq!(second.skipped_identical, 5);
    assert_eq!(second.failed.len(), 0);
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

#[tokio::test]
async fn corrupted_source_is_not_copied() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    let seeded = seed(&db, &source).await;
    let destination = azurite().await;
    let target = &seeded[TARGET];

    let object_path: PathBuf = dir.path().join("objects").join(target.key.as_str());
    let mut on_disk = std::fs::read(&object_path).expect("read PVC object");
    on_disk[0] ^= 0xFF;
    std::fs::write(&object_path, &on_disk).expect("corrupt PVC object");

    let report = copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("copy with a corrupted source");
    assert_eq!(report.copied, 4);
    assert_eq!(
        report.failed.len(),
        1,
        "exactly the corrupted key must fail"
    );
    assert_eq!(report.failed[0].0.as_str(), target.key.as_str());
    assert_eq!(report.failed[0].1, "checksum mismatch");
    assert!(
        destination
            .head(&target.key)
            .await
            .expect("destination head")
            .is_none(),
        "a corrupted source must not reach the destination"
    );
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

#[tokio::test]
async fn switch_to_destination_after_parity() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    let seeded = seed(&db, &source).await;
    let destination = azurite().await;
    copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("copy missing");

    let router = ReadRouter::new(source.clone(), destination.clone());
    assert!(
        matches!(router.side(), ReadSide::Source),
        "starts on source"
    );

    let Ok(report) = router.switch_to_destination(&db.app).await else {
        panic!("switch must succeed after a complete copy");
    };
    assert!(report.is_complete(), "switch must return a complete report");
    assert!(matches!(router.side(), ReadSide::Destination));
    for item in &seeded {
        assert_eq!(read_all(&router, &item.key).await, item.bytes);
    }

    router.switch_to_source();
    assert!(
        matches!(router.side(), ReadSide::Source),
        "rollback restores source"
    );
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

#[tokio::test]
async fn partial_copy_keeps_source_missing_object() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    let seeded = seed(&db, &source).await;
    let destination = azurite().await;
    copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("copy all");
    let target = &seeded[TARGET];
    destination
        .delete(&target.key)
        .await
        .expect("delete one destination object");

    let router = ReadRouter::new(source.clone(), destination.clone());
    match router.switch_to_destination(&db.app).await {
        Err(SwitchError::ParityNotReached(report)) => {
            assert_eq!(report.missing.len(), 1, "exactly one missing key");
            assert_eq!(report.missing[0].as_str(), target.key.as_str());
        }
        Err(SwitchError::Artifact(err)) => panic!("switch failed with an artifact error: {err}"),
        Ok(_) => panic!("switch must be refused while an object is missing"),
    }
    assert!(
        matches!(router.side(), ReadSide::Source),
        "side must stay on source"
    );
    assert_eq!(read_all(&router, &target.key).await, target.bytes);
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

#[tokio::test]
async fn partial_copy_keeps_source_corrupted_object() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    let seeded = seed(&db, &source).await;
    let destination = azurite().await;
    copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("copy all");
    let target = &seeded[TARGET];
    destination
        .overwrite_raw(&target.key, Bytes::from(vec![0xAB; target.bytes.len()]))
        .await
        .expect("replace destination bytes");

    let router = ReadRouter::new(source.clone(), destination.clone());
    match router.switch_to_destination(&db.app).await {
        Err(SwitchError::ParityNotReached(report)) => {
            assert_eq!(report.corrupted.len(), 1, "exactly one corrupted key");
            assert_eq!(report.corrupted[0].as_str(), target.key.as_str());
        }
        Err(SwitchError::Artifact(err)) => panic!("switch failed with an artifact error: {err}"),
        Ok(_) => panic!("switch must be refused while an object is corrupted"),
    }
    assert!(matches!(router.side(), ReadSide::Source));
    assert_eq!(
        read_all(&router, &target.key).await,
        target.bytes,
        "reads must keep succeeding from the source"
    );

    let repair = copy_missing(&db.app, &*source, &*destination)
        .await
        .expect("repair copy");
    assert_eq!(repair.copied, 1, "the corrupted object is copied again");
    assert_eq!(repair.failed.len(), 0);

    let Ok(report) = router.switch_to_destination(&db.app).await else {
        panic!("switch must succeed once the destination is repaired");
    };
    assert!(report.is_complete());
    assert!(matches!(router.side(), ReadSide::Destination));
    assert_eq!(read_all(&router, &target.key).await, target.bytes);
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

/// Test-only wrapper whose `put` fails from the third call onwards.
struct FailFromThirdPut {
    inner: Arc<dyn ArtifactStore>,
    calls: AtomicUsize,
}

#[async_trait]
impl ArtifactStore for FailFromThirdPut {
    async fn put(
        &self,
        key: &StorageKey,
        body: ByteStream,
        limits: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call >= 3 {
            return Err(StoreError::Io(std::io::Error::other(
                "injected put failure",
            )));
        }
        self.inner.put(key, body, limits).await
    }

    async fn get(&self, key: &StorageKey) -> Result<ObjectStream, StoreError> {
        self.inner.get(key).await
    }

    async fn head(&self, key: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        self.inner.head(key).await
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StoreError> {
        self.inner.delete(key).await
    }
}

#[tokio::test]
async fn interrupted_copy_keeps_source() {
    let db = TestDb::fresh().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let source = open_pvc(&dir).await;
    let seeded = seed(&db, &source).await;
    let destination = azurite().await;

    let failing = FailFromThirdPut {
        inner: destination.clone(),
        calls: AtomicUsize::new(0),
    };
    let report = copy_missing(&db.app, &*source, &failing)
        .await
        .expect("interrupted copy still returns a report");
    assert_eq!(report.failed.len(), 3, "puts from the third call fail");
    assert_eq!(
        report.copied, 2,
        "two puts complete before the interruption"
    );

    let router = ReadRouter::new(source.clone(), destination.clone());
    match router.switch_to_destination(&db.app).await {
        Err(SwitchError::ParityNotReached(_)) => {}
        Err(SwitchError::Artifact(err)) => panic!("switch failed with an artifact error: {err}"),
        Ok(_) => panic!("switch must be refused after an interrupted copy"),
    }
    assert!(matches!(router.side(), ReadSide::Source));
    for item in &seeded {
        assert_eq!(read_all(&router, &item.key).await, item.bytes);
    }
    destination
        .drop_container()
        .await
        .expect("drop Azurite container");
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|name| name != std::ffi::OsStr::new("target"))
            {
                files_under(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

fn contains_any(path: &Path, needles: &[&str]) -> bool {
    let bytes = std::fs::read(path).expect("read file");
    let text = String::from_utf8_lossy(&bytes).to_lowercase();
    needles.iter().any(|needle| text.contains(needle))
}

/// Azurite stays test-only: product crates reach olympus-testkit only as a dev-dependency,
/// production surfaces never mention Azurite, and only test-only modules name its variable.
#[test]
fn azurite_is_test_only() {
    let root = repo_root();

    // (a) Product crates list olympus-testkit only under [dev-dependencies].
    let products = [
        "olympus-api",
        "olympus-orchestrator",
        "olympus-app",
        "olympus-domain",
        "olympus-postgres",
        "olympus-blobstore",
        "olympus-platform",
    ];
    let mut offenders = Vec::new();
    for product in products {
        let manifest =
            std::fs::read_to_string(root.join("crates").join(product).join("Cargo.toml"))
                .unwrap_or_else(|e| panic!("cannot read the {product} manifest: {e}"));
        if names_normal_dependency(&manifest, "olympus-testkit") {
            offenders.push(product);
        }
    }
    assert!(
        offenders.is_empty(),
        "olympus-testkit must be a dev-dependency only, but these manifests list it under [dependencies] or [build-dependencies]: {offenders:?}"
    );

    // (b) Production API and deployment surfaces never mention Azurite.
    let mut surfaces: Vec<PathBuf> = Vec::new();
    for dir in ["crates/olympus-api/src", "crates/olympus-orchestrator/src"] {
        let path = root.join(dir);
        assert!(path.is_dir(), "{dir} must exist");
        files_under(&path, &mut surfaces);
    }
    let deploy = root.join("deploy");
    if deploy.is_dir() {
        files_under(&deploy, &mut surfaces);
    }
    surfaces.push(root.join("compose.yaml"));
    let forbidden_surface = ["azurite", "devstoreaccount1", "azuritestore"];
    let offenders: Vec<String> = surfaces
        .iter()
        .filter(|p| contains_any(p, &forbidden_surface))
        .map(|p| p.display().to_string())
        .collect();
    assert!(
        offenders.is_empty(),
        "Azurite must not appear in production surfaces: {offenders:?}"
    );

    // (c) No source file outside the test-only modules and the tests folders names the Azurite variable.
    let mut sources = Vec::new();
    files_under(&root.join("crates"), &mut sources);
    let allowed = [
        "crates/olympus-testkit/src/azurite.rs",
        "crates/olympus-testkit/src/artifact_contract.rs",
    ];
    let variable_offenders: Vec<String> = sources
        .iter()
        .filter(|p| {
            let relative = p
                .strip_prefix(&root)
                .expect("path under repository root")
                .to_string_lossy()
                .replace('\\', "/");
            !allowed.contains(&relative.as_str())
                && !relative.starts_with("crates/olympus-testkit/tests/")
        })
        .filter(|p| {
            let bytes = std::fs::read(p).expect("read source");
            String::from_utf8_lossy(&bytes).contains("OLYMPUS_AZURE")
        })
        .map(|p| p.display().to_string())
        .collect();
    assert!(
        variable_offenders.is_empty(),
        "OLYMPUS_AZURE must not appear outside the test-only modules: {variable_offenders:?}"
    );
}

/// True when a `[dependencies]`, `[build-dependencies]` or target-specific table of the manifest names `dep`.
fn names_normal_dependency(manifest: &str, dep: &str) -> bool {
    let dep_tables = [
        format!("dependencies.{dep}"),
        format!("build-dependencies.{dep}"),
    ];
    let mut in_normal_table = false;
    for raw in manifest.lines() {
        let line = raw.trim();
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if dep_tables
                .iter()
                .any(|t| header == t || header.ends_with(&format!(".{t}")))
            {
                return true;
            }
            in_normal_table = header == "dependencies"
                || header == "build-dependencies"
                || header.ends_with(".dependencies")
                || header.ends_with(".build-dependencies");
            continue;
        }
        let names_dep = line
            .strip_prefix(dep)
            .is_some_and(|rest| rest.starts_with([' ', '=', '.']));
        if in_normal_table && names_dep {
            return true;
        }
    }
    false
}

#[test]
fn missing_azurite_url_message_is_actionable() {
    let unset = azurite_url_from(None).expect_err("an unset variable must be an error");
    assert_eq!(
        unset,
        "OLYMPUS_TEST_AZURITE_URL is not set. Blob compatibility tests need Azurite: run 'docker compose -f tests/fixtures/azurite/compose.yaml up -d --wait' and export OLYMPUS_TEST_AZURITE_URL=http://127.0.0.1:55100/devstoreaccount1"
    );
    assert!(unset.contains(UP_COMMAND), "{unset}");

    let remote = azurite_url_from(Some("http://example.com:10000/x"))
        .expect_err("a non-local host must be refused");
    assert_eq!(
        remote,
        "OLYMPUS_TEST_AZURITE_URL must point to a local Azurite; refusing 'example.com'"
    );
}
