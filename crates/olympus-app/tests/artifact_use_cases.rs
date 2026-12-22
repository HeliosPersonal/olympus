use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, TimeZone, Utc};
use futures::{StreamExt, stream};
use olympus_app::artifacts::{
    ArtifactCatalog, ArtifactError, ArtifactView, CatalogError, ListRunArtifacts, NewArtifact,
    OpenArtifact, UploadArtifact, VerifyArtifact,
    store::{ArtifactStore, ByteStream, ObjectStream, PutLimits, StoreError, StoredObject},
};
use olympus_domain::{
    artifacts::key::StorageKey,
    clock::Clock,
    domain::actor::Actor,
    ids::{ArtifactId, ProjectId, RunId},
};
use uuid::Uuid;

fn checksum(data: &[u8]) -> [u8; 32] {
    if data == b"hello" {
        [
            0x2c, 0xf2, 0x4d, 0xba, 0x5f, 0xb0, 0xa3, 0x0e, 0x26, 0xe8, 0x3b, 0x2a, 0xc5, 0xb9,
            0xe2, 0x9e, 0x1b, 0x16, 0x1e, 0x5c, 0x1f, 0xa7, 0x42, 0x5e, 0x73, 0x04, 0x33, 0x62,
            0x93, 0x8b, 0x98, 0x24,
        ]
    } else {
        [0; 32]
    }
}

#[derive(Default)]
struct Fake {
    object: Mutex<Option<Vec<u8>>>,
    rows: Mutex<Vec<(ArtifactView, StorageKey)>>,
    calls: Mutex<Vec<&'static str>>,
    reject_scope: bool,
    fail_insert: bool,
}
impl Fake {
    fn record(&self, name: &'static str) {
        self.calls
            .lock()
            .expect("test fixture operation succeeds")
            .push(name);
    }
}
fn failure() -> CatalogError {
    CatalogError::from(std::io::Error::other("catalog failure"))
}
#[async_trait]
impl ArtifactCatalog for Fake {
    async fn check_scope(&self, _: &NewArtifact) -> Result<(), CatalogError> {
        self.record("scope");
        if self.reject_scope {
            Err(failure())
        } else {
            Ok(())
        }
    }
    async fn insert(
        &self,
        meta: &NewArtifact,
        id: ArtifactId,
        key: &StorageKey,
        object: &StoredObject,
        now: DateTime<Utc>,
        _: Option<olympus_app::artifacts::UploadFailpoint>,
    ) -> Result<ArtifactView, CatalogError> {
        self.record("insert");
        if self.fail_insert {
            return Err(failure());
        }
        let view = ArtifactView {
            id,
            project_id: meta.project_id,
            run_id: meta.run_id,
            step_id: meta.step_id,
            attempt_id: meta.attempt_id,
            name: meta.name.clone(),
            media_type: meta.media_type.clone(),
            size_bytes: object.size as i64,
            sha256: object
                .sha256
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            created_at: now,
        };
        self.rows
            .lock()
            .expect("test fixture operation succeeds")
            .push((view.clone(), key.clone()));
        Ok(view)
    }
    async fn find(
        &self,
        project: ProjectId,
        id: ArtifactId,
    ) -> Result<Option<(ArtifactView, StorageKey)>, CatalogError> {
        self.record("find");
        Ok(self
            .rows
            .lock()
            .expect("test fixture operation succeeds")
            .iter()
            .find(|(row, _)| row.project_id == project && row.id == id)
            .cloned())
    }
    async fn list_for_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<ArtifactView>, CatalogError> {
        self.record("list");
        Ok(self
            .rows
            .lock()
            .expect("test fixture operation succeeds")
            .iter()
            .filter(|(row, _)| row.project_id == project && row.run_id == run)
            .map(|(row, _)| row.clone())
            .collect())
    }
}
#[async_trait]
impl ArtifactStore for Fake {
    async fn put(
        &self,
        _: &StorageKey,
        mut body: ByteStream,
        _: PutLimits,
    ) -> Result<StoredObject, StoreError> {
        self.record("put");
        let mut data = Vec::new();
        while let Some(chunk) = body.next().await {
            data.extend_from_slice(&chunk?);
        }
        let result = StoredObject {
            size: data.len() as u64,
            sha256: checksum(&data),
        };
        *self.object.lock().expect("test fixture operation succeeds") = Some(data);
        Ok(result)
    }
    async fn get(&self, _: &StorageKey) -> Result<ObjectStream, StoreError> {
        self.record("get");
        let data = self
            .object
            .lock()
            .expect("test fixture operation succeeds")
            .clone()
            .ok_or(StoreError::NotFound)?;
        Ok(ObjectStream {
            size: data.len() as u64,
            stream: Box::pin(stream::once(async move { Ok(Bytes::from(data)) })),
        })
    }
    async fn head(&self, _: &StorageKey) -> Result<Option<StoredObject>, StoreError> {
        self.record("head");
        Ok(self
            .object
            .lock()
            .expect("test fixture operation succeeds")
            .as_ref()
            .map(|data| StoredObject {
                size: data.len() as u64,
                sha256: checksum(data),
            }))
    }
    async fn delete(&self, _: &StorageKey) -> Result<(), StoreError> {
        self.record("delete");
        *self.object.lock().expect("test fixture operation succeeds") = None;
        Ok(())
    }
}
struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0)
            .single()
            .expect("test fixture operation succeeds")
    }
}
fn meta() -> NewArtifact {
    NewArtifact {
        project_id: ProjectId(Uuid::from_u128(1)),
        run_id: RunId(Uuid::from_u128(2)),
        step_id: None,
        attempt_id: None,
        name: "result.txt".into(),
        media_type: "text/plain".into(),
        created_by: Actor::Machine("agent".into()),
    }
}
fn body() -> ByteStream {
    Box::pin(stream::once(async { Ok(Bytes::from_static(b"hello")) }))
}
fn limits() -> PutLimits {
    PutLimits {
        max_bytes: 100,
        expected_sha256: None,
    }
}
async fn upload(fake: Arc<Fake>) -> Result<ArtifactView, ArtifactError> {
    UploadArtifact::new(fake.clone(), fake, Arc::new(FixedClock))
        .execute(meta(), body(), limits())
        .await
}

#[tokio::test]
async fn upload_open_list_verify_round_trip() {
    let fake = Arc::new(Fake::default());
    let row = upload(fake.clone())
        .await
        .expect("test fixture operation succeeds");
    let (opened, mut object) = OpenArtifact::new(fake.clone(), fake.clone())
        .execute(row.project_id, row.id)
        .await
        .expect("test fixture operation succeeds");
    assert_eq!(opened, row);
    assert_eq!(
        object
            .stream
            .next()
            .await
            .expect("test fixture operation succeeds")
            .expect("test fixture operation succeeds"),
        Bytes::from_static(b"hello")
    );
    let mut second = row.clone();
    second.id = ArtifactId(Uuid::from_u128(99));
    fake.rows
        .lock()
        .expect("test fixture operation succeeds")
        .insert(
            0,
            (
                second.clone(),
                StorageKey::new(second.project_id, second.id),
            ),
        );
    let listed = ListRunArtifacts::new(fake.clone())
        .execute(row.project_id, row.run_id)
        .await
        .expect("test fixture operation succeeds");
    assert_eq!(listed, vec![second, row.clone()]);
    VerifyArtifact::new(fake.clone(), fake.clone())
        .execute(row.project_id, row.id)
        .await
        .expect("test fixture operation succeeds");
    assert_eq!(
        *fake.calls.lock().expect("test fixture operation succeeds"),
        vec![
            "scope", "put", "insert", "find", "get", "list", "find", "head"
        ]
    );
}
#[tokio::test]
async fn upload_rejects_scope_before_put() {
    let fake = Arc::new(Fake {
        reject_scope: true,
        ..Default::default()
    });
    assert!(upload(fake.clone()).await.is_err());
    assert_eq!(
        *fake.calls.lock().expect("test fixture operation succeeds"),
        vec!["scope"]
    );
    assert!(
        fake.object
            .lock()
            .expect("test fixture operation succeeds")
            .is_none()
    );
}
#[tokio::test]
async fn upload_deletes_object_on_catalog_failure() {
    let fake = Arc::new(Fake {
        fail_insert: true,
        ..Default::default()
    });
    assert!(upload(fake.clone()).await.is_err());
    assert_eq!(
        *fake.calls.lock().expect("test fixture operation succeeds"),
        vec!["scope", "put", "insert", "delete"]
    );
    assert!(
        fake.object
            .lock()
            .expect("test fixture operation succeeds")
            .is_none()
    );
}
#[tokio::test]
async fn open_missing_object_is_gone() {
    let fake = Arc::new(Fake::default());
    let row = upload(fake.clone())
        .await
        .expect("test fixture operation succeeds");
    *fake.object.lock().expect("test fixture operation succeeds") = None;
    assert!(matches!(
        OpenArtifact::new(fake.clone(), fake.clone())
            .execute(row.project_id, row.id)
            .await,
        Err(ArtifactError::Gone)
    ));
}
#[tokio::test]
async fn verify_rejects_checksum_mismatch() {
    let fake = Arc::new(Fake::default());
    let row = upload(fake.clone())
        .await
        .expect("test fixture operation succeeds");
    *fake.object.lock().expect("test fixture operation succeeds") = Some(b"tampered".to_vec());
    assert!(matches!(
        VerifyArtifact::new(fake.clone(), fake.clone())
            .execute(row.project_id, row.id)
            .await,
        Err(ArtifactError::ChecksumMismatch)
    ));
}
