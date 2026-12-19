//! Service-level tests for sealed artifact uploads (T8, AC-08). Database-backed.

use bytes::Bytes;
use chrono::{Duration, TimeZone, Utc};
use futures::{StreamExt, stream};
use olympus_core::{
    artifacts::{
        key::StorageKey,
        pvc::PvcStore,
        service::{
            ArtifactError, ArtifactView, NewArtifact, UploadFailpoint, list_for_run, open, upload,
            upload_with_failpoint, validate_name, verify,
        },
        store::{ArtifactStore, ByteStream, PutLimits, StoreError},
    },
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, new_id},
    testing::{ManualClock, TestDb, fixtures::insert_ready_steps},
};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

struct Scope {
    project: ProjectId,
    run: RunId,
    step: StepId,
    attempt: AttemptId,
}

async fn scope(db: &TestDb) -> Scope {
    let now = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
    let step = insert_ready_steps(db, 1, now).await[0];
    let row = sqlx::query("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
        .bind(step)
        .fetch_one(&db.admin)
        .await
        .expect("step row");
    let project = ProjectId(row.get("project_id"));
    let run = RunId(row.get("run_id"));
    let attempt = AttemptId(new_id());
    sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at) VALUES ($1,$2,$3,$4,1,0,1,'worker','started',now())")
        .bind(attempt).bind(project).bind(run).bind(step)
        .execute(&db.admin).await.expect("attempt row");
    Scope {
        project,
        run,
        step,
        attempt,
    }
}

fn meta(s: &Scope, name: &str) -> NewArtifact {
    NewArtifact {
        project_id: s.project,
        run_id: s.run,
        step_id: Some(s.step),
        attempt_id: Some(s.attempt),
        name: name.into(),
        media_type: "text/plain".into(),
        created_by: Actor::Machine("agent-1".into()),
    }
}

fn body(data: &[u8]) -> ByteStream {
    let items: Vec<Result<Bytes, std::io::Error>> = vec![Ok(Bytes::copy_from_slice(data))];
    Box::pin(stream::iter(items))
}

fn limits() -> PutLimits {
    PutLimits {
        max_bytes: 1 << 20,
        expected_sha256: None,
    }
}

fn clock() -> ManualClock {
    ManualClock::new(Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap())
}

async fn store() -> (TempDir, PvcStore) {
    let dir = TempDir::new().expect("tempdir");
    let store = PvcStore::open(dir.path().to_path_buf())
        .await
        .expect("open store");
    (dir, store)
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(files_under(&path));
            } else {
                out.push(path);
            }
        }
    }
    out
}

async fn count(db: &TestDb, sql: &str, run: RunId) -> i64 {
    sqlx::query_scalar(sql)
        .bind(run)
        .fetch_one(&db.admin)
        .await
        .expect("count")
}

async fn read_all(mut object: olympus_core::artifacts::store::ObjectStream) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(chunk) = object.stream.next().await {
        out.extend_from_slice(&chunk.expect("chunk"));
    }
    out
}

#[tokio::test]
async fn upload_records_scoped_metadata() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (dir, store) = store().await;
    let data = b"artifact payload bytes";
    let view = upload(
        &db.app,
        &store,
        &clock(),
        meta(&s, "report.txt"),
        body(data),
        limits(),
    )
    .await
    .expect("upload");

    let digest: [u8; 32] = Sha256::digest(data).into();
    assert_eq!(view.id.0.get_version_num(), 7, "artifact id must be UUIDv7");
    assert_eq!(view.sha256, hex::encode(digest));
    assert_eq!(view.size_bytes, data.len() as i64);

    let row = sqlx::query("SELECT project_id, run_id, step_id, attempt_id, name, size_bytes, sha256, storage_key FROM olympus.artifact WHERE id = $1")
        .bind(view.id).fetch_one(&db.admin).await.expect("artifact row");
    assert_eq!(ProjectId(row.get("project_id")), s.project);
    assert_eq!(RunId(row.get("run_id")), s.run);
    assert_eq!(StepId(row.get("step_id")), s.step);
    assert_eq!(AttemptId(row.get("attempt_id")), s.attempt);
    assert_eq!(row.get::<String, _>("name"), "report.txt");
    assert_eq!(row.get::<i64, _>("size_bytes"), data.len() as i64);
    assert_eq!(row.get::<Vec<u8>, _>("sha256"), digest.to_vec());
    assert_eq!(
        row.get::<String, _>("storage_key"),
        format!("projects/{}/artifacts/{}", s.project.0, view.id.0)
    );
    assert!(
        dir.path()
            .join("objects")
            .join(row.get::<String, _>("storage_key"))
            .is_file()
    );

    let event = sqlx::query("SELECT payload, step_id, attempt_id FROM olympus.execution_history WHERE run_id = $1 AND event_name = 'artifact.artifact.sealed'")
        .bind(s.run).fetch_one(&db.admin).await.expect("sealed event");
    let payload: serde_json::Value = event.get("payload");
    assert_eq!(
        payload,
        serde_json::json!({
            "schema_version": 1,
            "artifact_id": view.id.0.to_string(),
            "size_bytes": data.len(),
            "sha256": hex::encode(digest),
        })
    );
    assert!(payload.get("name").is_none());
}

#[tokio::test]
async fn artifact_in_other_project_run_is_rejected() {
    let db = TestDb::fresh().await;
    let a = scope(&db).await;
    let b = scope(&db).await;
    let (dir, store) = store().await;
    let mut m = meta(&a, "x.txt");
    m.run_id = b.run;
    m.step_id = None;
    m.attempt_id = None;
    let result = upload(&db.app, &store, &clock(), m, body(b"data"), limits()).await;
    assert!(
        matches!(result, Err(ArtifactError::RunNotFound)),
        "{result:?}"
    );
    assert!(files_under(&dir.path().join("objects")).is_empty());
    assert!(files_under(&dir.path().join("tmp")).is_empty());
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.artifact")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn crash_between_rename_and_insert_is_unreadable() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (dir, store) = store().await;
    let result = upload_with_failpoint(
        &db.app,
        &store,
        &clock(),
        meta(&s, "x.txt"),
        body(b"orphan"),
        limits(),
        UploadFailpoint::AfterRename,
    )
    .await;
    assert!(matches!(result, Err(ArtifactError::Injected)), "{result:?}");
    assert_eq!(files_under(&dir.path().join("objects")).len(), 1);
    let rows = count(
        &db,
        "SELECT count(*) FROM olympus.artifact WHERE run_id = $1",
        s.run,
    )
    .await;
    assert_eq!(rows, 0);
    assert!(
        list_for_run(&db.app, s.project, s.run)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn failure_before_insert_commit_leaves_no_row_or_event() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (dir, store) = store().await;
    let result = upload_with_failpoint(
        &db.app,
        &store,
        &clock(),
        meta(&s, "x.txt"),
        body(b"rolled back"),
        limits(),
        UploadFailpoint::BeforeInsertCommit,
    )
    .await;
    assert!(matches!(result, Err(ArtifactError::Injected)), "{result:?}");
    assert_eq!(files_under(&dir.path().join("objects")).len(), 1);
    let rows = count(
        &db,
        "SELECT count(*) FROM olympus.artifact WHERE run_id = $1",
        s.run,
    )
    .await;
    assert_eq!(rows, 0);
    let events = count(
        &db,
        "SELECT count(*) FROM olympus.execution_history WHERE run_id = $1 AND event_name = 'artifact.artifact.sealed'",
        s.run,
    )
    .await;
    assert_eq!(events, 0);
    assert!(
        list_for_run(&db.app, s.project, s.run)
            .await
            .unwrap()
            .is_empty()
    );
}

#[test]
fn validate_name_rejects_nul_and_limits() {
    assert!(matches!(
        validate_name("a\0b"),
        Err(ArtifactError::InvalidName)
    ));
    assert!(validate_name(&"é".repeat(255)).is_ok());
    assert!(matches!(
        validate_name(&"é".repeat(256)),
        Err(ArtifactError::InvalidName)
    ));
    assert!(matches!(validate_name(""), Err(ArtifactError::InvalidName)));
    for bad in ["..", ".", "a/b", "a\\b", "../x"] {
        assert!(
            matches!(validate_name(bad), Err(ArtifactError::InvalidName)),
            "{bad}"
        );
    }
    let decoded = percent_decode("%2e%2e");
    assert_eq!(decoded, "..");
    assert!(matches!(
        validate_name(&decoded),
        Err(ArtifactError::InvalidName)
    ));
    assert!(validate_name("report.txt").is_ok());
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(
                u8::from_str_radix(&input[i + 1..i + 3], 16)
                    .expect("percent escape holds two hex digits"),
            );
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).expect("decoded bytes are valid UTF-8")
}

#[tokio::test]
async fn open_returns_bytes_hides_other_projects_and_reports_gone() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let other = scope(&db).await;
    let (_dir, store) = store().await;
    let data = b"download me";
    let view = upload(
        &db.app,
        &store,
        &clock(),
        meta(&s, "d.txt"),
        body(data),
        limits(),
    )
    .await
    .expect("upload");

    let (opened, object) = open(&db.app, &store, s.project, view.id)
        .await
        .expect("open");
    assert_eq!(opened.id, view.id);
    assert_eq!(object.size, data.len() as u64);
    assert_eq!(read_all(object).await, data);

    let foreign = open(&db.app, &store, other.project, view.id).await;
    assert!(matches!(foreign, Err(ArtifactError::NotFound)));
    let unknown = open(&db.app, &store, s.project, ArtifactId(new_id())).await;
    assert!(matches!(unknown, Err(ArtifactError::NotFound)));

    let key = StorageKey::new(s.project, view.id);
    store.delete(&key).await.expect("sweep");
    let gone = open(&db.app, &store, s.project, view.id).await;
    assert!(matches!(gone, Err(ArtifactError::Gone)));
    let still = open(&db.app, &store, other.project, view.id).await;
    assert!(matches!(still, Err(ArtifactError::NotFound)));
    let rows = count(
        &db,
        "SELECT count(*) FROM olympus.artifact WHERE run_id = $1",
        s.run,
    )
    .await;
    assert_eq!(rows, 1, "the row is never deleted");
}

#[tokio::test]
async fn verify_detects_tampering() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (dir, store) = store().await;
    let view = upload(
        &db.app,
        &store,
        &clock(),
        meta(&s, "v.txt"),
        body(b"original"),
        limits(),
    )
    .await
    .expect("upload");
    verify(&db.app, &store, s.project, view.id)
        .await
        .expect("verify ok");

    let path = dir
        .path()
        .join("objects")
        .join(StorageKey::new(s.project, view.id).as_str());
    std::fs::write(&path, b"tampered").expect("tamper");
    let result = verify(&db.app, &store, s.project, view.id).await;
    assert!(
        matches!(result, Err(ArtifactError::ChecksumMismatch)),
        "{result:?}"
    );
}

#[tokio::test]
async fn list_for_run_orders_by_created_at_then_id() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (_dir, store) = store().await;
    let clock = clock();
    let start = Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap();

    let mut ids: Vec<(chrono::DateTime<Utc>, ArtifactId)> = Vec::new();
    for (offset, name) in [(20, "late"), (0, "early"), (10, "tie-a"), (10, "tie-b")] {
        clock.set(start + Duration::seconds(offset));
        let view: ArtifactView = upload(
            &db.app,
            &store,
            &clock,
            meta(&s, name),
            body(name.as_bytes()),
            limits(),
        )
        .await
        .expect("upload");
        ids.push((view.created_at, view.id));
    }
    ids.sort_by_key(|(at, id)| (*at, id.0));
    let listed: Vec<ArtifactId> = list_for_run(&db.app, s.project, s.run)
        .await
        .expect("list")
        .into_iter()
        .map(|v| v.id)
        .collect();
    assert_eq!(
        listed,
        ids.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    );

    let other = scope(&db).await;
    assert!(
        list_for_run(&db.app, other.project, s.run)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn artifact_rows_are_immutable() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (_dir, store) = store().await;
    let view = upload(
        &db.app,
        &store,
        &clock(),
        meta(&s, "i.txt"),
        body(b"immutable"),
        limits(),
    )
    .await
    .expect("upload");
    for sql in [
        "UPDATE olympus.artifact SET name = 'other' WHERE id = $1",
        "DELETE FROM olympus.artifact WHERE id = $1",
    ] {
        let err = sqlx::query(sql)
            .bind(view.id)
            .execute(&db.app)
            .await
            .expect_err("mutation must fail");
        let code = err
            .as_database_error()
            .and_then(|e| e.code())
            .map(|c| c.to_string());
        assert_eq!(code.as_deref(), Some("42501"), "{sql}");
    }
}

#[tokio::test]
async fn oversized_upload_stores_nothing() {
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (dir, store) = store().await;
    let small = PutLimits {
        max_bytes: 4,
        expected_sha256: None,
    };
    let result = upload(
        &db.app,
        &store,
        &clock(),
        meta(&s, "big.txt"),
        body(b"12345"),
        small,
    )
    .await;
    assert!(matches!(result, Err(ArtifactError::TooLarge)), "{result:?}");
    assert!(files_under(dir.path()).is_empty());
    let rows = count(
        &db,
        "SELECT count(*) FROM olympus.artifact WHERE run_id = $1",
        s.run,
    )
    .await;
    assert_eq!(rows, 0);
    let _ = StoreError::NotFound;
}
