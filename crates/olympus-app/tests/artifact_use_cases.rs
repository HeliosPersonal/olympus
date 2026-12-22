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
use sha2::{Digest, Sha256};
use uuid::Uuid;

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
        self.calls.lock().unwrap().push(name);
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
            sha256: hex::encode(object.sha256),
            created_at: now,
        };
        self.rows.lock().unwrap().push((view.clone(), key.clone()));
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
            .unwrap()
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
            .unwrap()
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
            sha256: Sha256::digest(&data).into(),
        };
        *self.object.lock().unwrap() = Some(data);
        Ok(result)
    }
    async fn get(&self, _: &StorageKey) -> Result<ObjectStream, StoreError> {
        self.record("get");
        let data = self
            .object
            .lock()
            .unwrap()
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
            .unwrap()
            .as_ref()
            .map(|data| StoredObject {
                size: data.len() as u64,
                sha256: Sha256::digest(data).into(),
            }))
    }
    async fn delete(&self, _: &StorageKey) -> Result<(), StoreError> {
        self.record("delete");
        *self.object.lock().unwrap() = None;
        Ok(())
    }
}
struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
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
    let row = upload(fake.clone()).await.unwrap();
    let (opened, mut object) = OpenArtifact::new(fake.clone(), fake.clone())
        .execute(row.project_id, row.id)
        .await
        .unwrap();
    assert_eq!(opened, row);
    assert_eq!(
        object.stream.next().await.unwrap().unwrap(),
        Bytes::from_static(b"hello")
    );
    let mut second = row.clone();
    second.id = ArtifactId(Uuid::from_u128(99));
    fake.rows.lock().unwrap().insert(
        0,
        (
            second.clone(),
            StorageKey::new(second.project_id, second.id),
        ),
    );
    let listed = ListRunArtifacts::new(fake.clone())
        .execute(row.project_id, row.run_id)
        .await
        .unwrap();
    assert_eq!(listed, vec![second, row.clone()]);
    VerifyArtifact::new(fake.clone(), fake.clone())
        .execute(row.project_id, row.id)
        .await
        .unwrap();
    assert_eq!(
        *fake.calls.lock().unwrap(),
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
    assert_eq!(*fake.calls.lock().unwrap(), vec!["scope"]);
    assert!(fake.object.lock().unwrap().is_none());
}
#[tokio::test]
async fn upload_deletes_object_on_catalog_failure() {
    let fake = Arc::new(Fake {
        fail_insert: true,
        ..Default::default()
    });
    assert!(upload(fake.clone()).await.is_err());
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec!["scope", "put", "insert", "delete"]
    );
    assert!(fake.object.lock().unwrap().is_none());
}
#[tokio::test]
async fn open_missing_object_is_gone() {
    let fake = Arc::new(Fake::default());
    let row = upload(fake.clone()).await.unwrap();
    *fake.object.lock().unwrap() = None;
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
    let row = upload(fake.clone()).await.unwrap();
    *fake.object.lock().unwrap() = Some(b"tampered".to_vec());
    assert!(matches!(
        VerifyArtifact::new(fake.clone(), fake.clone())
            .execute(row.project_id, row.id)
            .await,
        Err(ArtifactError::ChecksumMismatch)
    ));
}
