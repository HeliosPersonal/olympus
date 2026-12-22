// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
//! Service-level and HTTP route tests for sealed artifact uploads (T8, AC-08). Database-backed.
//!
//! Production API the route tests assume (the implementer must provide exactly this):
//! - `olympus_blobstore::config::{ArtifactSettings, ArtifactConfigError}` with
//!   `ArtifactSettings { pub root: PathBuf, pub max_bytes: u64 }` and
//!   `ArtifactSettings::from_lookup(&dyn Fn(&str) -> Option<String>) -> Result<Self, ArtifactConfigError>`.
//! - `AppState::with_artifacts(self, store: Arc<dyn ArtifactStore>, max_bytes: u64) -> AppState`,
//!   a builder that sets `artifacts` and `artifact_max_bytes`, so the existing
//!   `AppState::new(pool, clock)` call sites keep compiling. Tests build the router with
//!   `build_router_with_auth(AppState::new(pool, clock).with_artifacts(store, max), config)`.

use bytes::Bytes;
use chrono::{Duration, TimeZone, Utc};
use futures::{StreamExt, stream};
use olympus_app::{
    artifacts::ArtifactError, artifacts::ArtifactView, artifacts::NewArtifact,
    artifacts::store::ArtifactStore, artifacts::store::ByteStream, artifacts::store::PutLimits,
    artifacts::store::StoreError, artifacts::validate_name,
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    artifacts::key::StorageKey, domain::actor::Actor, ids::ArtifactId, ids::AttemptId,
    ids::ProjectId, ids::RunId, ids::StepId,
};
use olympus_postgres::UploadFailpoint;
use olympus_testkit::{
    ManualClock, TestDb, artifact_service::list_for_run, artifact_service::open,
    artifact_service::upload, artifact_service::upload_with_failpoint, artifact_service::verify,
    fixtures::insert_ready_steps, new_id,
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
        .bind(step.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("step row");
    let project = ProjectId(row.get("project_id"));
    let run = RunId(row.get("run_id"));
    let attempt = AttemptId(new_id());
    sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at) VALUES ($1,$2,$3,$4,1,0,1,'worker','started',now())")
        .bind(attempt.as_uuid()).bind(project.as_uuid()).bind(run.as_uuid()).bind(step.as_uuid())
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
        .bind(run.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("count")
}

async fn read_all(mut object: olympus_app::artifacts::store::ObjectStream) -> Vec<u8> {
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
        .bind(view.id.as_uuid()).fetch_one(&db.admin).await.expect("artifact row");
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
        .bind(s.run.as_uuid()).fetch_one(&db.admin).await.expect("sealed event");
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
            .bind(view.id.as_uuid())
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

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

mod config_tests {
    use olympus_blobstore::config::ArtifactSettings;
    use std::path::PathBuf;

    fn settings(
        root: Option<&str>,
        max: Option<&str>,
    ) -> Result<ArtifactSettings, olympus_blobstore::config::ArtifactConfigError> {
        let root = root.map(str::to_owned);
        let max = max.map(str::to_owned);
        ArtifactSettings::from_lookup(&move |key: &str| match key {
            "OLYMPUS_ARTIFACT_ROOT" => root.clone(),
            "OLYMPUS_ARTIFACT_MAX_BYTES" => max.clone(),
            _ => None,
        })
    }

    #[test]
    fn missing_root_fails() {
        assert!(settings(None, None).is_err());
        assert!(settings(None, Some("1024")).is_err());
    }

    #[test]
    fn max_bytes_defaults_to_256_mib() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let root = dir.path().to_str().expect("utf-8 path");
        let parsed = settings(Some(root), None).expect("settings");
        assert_eq!(parsed.max_bytes, 268_435_456);
        assert_eq!(parsed.root, PathBuf::from(root));
    }

    #[test]
    fn max_bytes_range_is_1_to_4_gib() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let root = dir.path().to_str().expect("utf-8 path");
        for ok in ["1", "1048576", "4294967296"] {
            let parsed = settings(Some(root), Some(ok)).expect(ok);
            assert_eq!(parsed.max_bytes, ok.parse::<u64>().expect("number"));
        }
        for bad in ["0", "4294967297", "-1", "abc", "1.5", ""] {
            assert!(settings(Some(root), Some(bad)).is_err(), "{bad:?}");
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP routes
// ---------------------------------------------------------------------------

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::{config::AuthConfig, machine::agent_token::mint_agent_token},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    storage::claims::Claim, storage::claims::ClaimConfig, storage::claims::claim_next,
    storage::claims::reclaim_expired,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};
use tower::ServiceExt;

const HOST: &str = "olympus.example.com";
const CSRF: &str = "csrf-fixture";
const OWNER_COOKIE: &str = "olympus_session=owner-session-token";
const GRANTED_COOKIE: &str = "olympus_session=granted-session-token";
const UNGRANTED_COOKIE: &str = "olympus_session=ungranted-session-token";
const AGENT_KEY: [u8; 32] = [42; 32];

fn auth_config(production: bool) -> AuthConfig {
    AuthConfig::from_lookup(|key| match (production, key) {
        (_, "OLYMPUS_ALLOWED_HOSTS") => Some(HOST.into()),
        (_, "OLYMPUS_PUBLIC_ORIGIN") => Some("https://olympus.example.com".into()),
        (_, "OLYMPUS_AGENT_TOKEN_KEY") => Some(STANDARD.encode(AGENT_KEY)),
        (false, "OLYMPUS_ENV") => Some("development".into()),
        (true, "OLYMPUS_ENV") => Some("production".into()),
        (true, "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION") => {
            Some("authenticated-source-and-protected-headers".into())
        }
        (true, "OLYMPUS_TRUSTED_PROXY_CIDRS") => Some("127.0.0.1/32".into()),
        (true, "OLYMPUS_OIDC_CLIENT_ID") => Some("olympus".into()),
        (true, "OLYMPUS_OIDC_CLIENT_SECRET") => Some("fake-secret".into()),
        (true, "OLYMPUS_CF_ACCESS_AUD") => Some("fake-audience".into()),
        (
            true,
            "OLYMPUS_OIDC_ISSUER"
            | "OLYMPUS_OIDC_AUTHORIZE_URL"
            | "OLYMPUS_OIDC_TOKEN_URL"
            | "OLYMPUS_OIDC_JWKS_URL"
            | "OLYMPUS_CF_ACCESS_ISSUER"
            | "OLYMPUS_CF_ACCESS_JWKS_URL",
        ) => Some("https://identity.example/test".into()),
        _ => None,
    })
    .expect("test configuration must be valid")
}

#[derive(Clone)]
enum Who {
    Owner,
    Granted,
    Ungranted,
    Agent(String),
    Anonymous,
    CookieAndBearer(String),
}

struct Resp {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("response must contain JSON")
    }
    fn code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .expect("error code")
            .to_owned()
    }
}

async fn send(router: &Router, request: Request<Body>) -> Resp {
    let response = router
        .clone()
        .oneshot(request)
        .await
        .expect("router must respond");
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body must be readable")
        .to_vec();
    Resp {
        status,
        headers,
        body,
    }
}

fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

async fn wait_for(what: &str, seconds: u64, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + StdDuration::from_secs(seconds);
    loop {
        if condition() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(StdDuration::from_millis(10)).await;
    }
}

fn channel_body() -> (
    tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>,
    Body,
) {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let stream = stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    (tx, Body::from_stream(stream))
}

fn chunked_body(total: usize, chunk: usize) -> Body {
    let mut items: Vec<Result<Bytes, std::io::Error>> = Vec::new();
    let mut left = total;
    while left > 0 {
        let n = left.min(chunk);
        items.push(Ok(Bytes::from(vec![b'x'; n])));
        left -= n;
    }
    Body::from_stream(stream::iter(items))
}

fn tmp_has_bytes(root: &Path) -> bool {
    files_under(&root.join("tmp"))
        .iter()
        .any(|p| std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
}

struct World {
    db: TestDb,
    dir: TempDir,
    store: Arc<PvcStore>,
    project: ProjectId,
    run: RunId,
    claim: Claim,
    other_project: ProjectId,
    other_run: RunId,
}

async fn project_and_run(db: &TestDb, step: StepId) -> (ProjectId, RunId) {
    let row = sqlx::query("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
        .bind(step.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("step row");
    (ProjectId(row.get("project_id")), RunId(row.get("run_id")))
}

impl World {
    async fn new() -> World {
        let db = TestDb::fresh().await;
        let past = Utc::now() - Duration::minutes(1);
        let step = insert_ready_steps(&db, 1, past).await[0];
        let claim = claim_next(
            &db.app,
            &SystemClock,
            "artifact-worker",
            &ClaimConfig::default(),
        )
        .await
        .expect("claim")
        .expect("ready step");
        assert_eq!(claim.step_id, step);
        let (project, run) = project_and_run(&db, step).await;
        let other_step = insert_ready_steps(&db, 1, past).await[0];
        let (other_project, other_run) = project_and_run(&db, other_step).await;

        for (id, subject, role) in [
            (1_u128, "owner", "owner"),
            (3, "granted", "observer"),
            (4, "ungranted", "observer"),
        ] {
            sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, $2, $3::member_role)")
                .bind(uuid::Uuid::from_u128(id)).bind(subject).bind(role)
                .execute(&db.app).await.expect("member");
        }
        for (session, member, token) in [
            (11_u128, 1_u128, "owner-session-token"),
            (13, 3, "granted-session-token"),
            (14, 4, "ungranted-session-token"),
        ] {
            sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, $2, $3, $4, now(), now() + interval '1 hour')")
                .bind(uuid::Uuid::from_u128(session)).bind(token_hash(token))
                .bind(uuid::Uuid::from_u128(member)).bind(CSRF)
                .execute(&db.app).await.expect("session");
        }
        sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)")
            .bind(uuid::Uuid::from_u128(3))
            .bind(project.as_uuid())
            .execute(&db.app)
            .await
            .expect("grant");

        let dir = TempDir::new().expect("tempdir");
        let store = Arc::new(
            PvcStore::open(dir.path().to_path_buf())
                .await
                .expect("open store"),
        );
        World {
            db,
            dir,
            store,
            project,
            run,
            claim,
            other_project,
            other_run,
        }
    }

    fn router_with(&self, production: bool, max_bytes: u64) -> Router {
        let state = AppState::new(self.db.app.clone(), Arc::new(SystemClock))
            .with_artifacts(self.store.clone(), max_bytes);
        build_router_with_auth(state, auth_config(production))
    }

    fn token(&self) -> String {
        mint_agent_token(
            &AGENT_KEY,
            self.claim.attempt_id,
            self.claim.fencing_token,
            Utc::now() + Duration::minutes(5),
        )
    }

    fn agent(&self) -> Who {
        Who::Agent(self.token())
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn base_headers(&self, name: &str) -> Vec<(&'static str, String)> {
        vec![
            ("x-olympus-run-id", self.run.0.to_string()),
            ("x-olympus-artifact-name", name.to_owned()),
        ]
    }

    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM olympus.artifact")
            .fetch_one(&self.db.admin)
            .await
            .expect("count")
    }

    async fn assert_nothing_stored(&self) {
        assert!(
            files_under(&self.root().join("objects")).is_empty(),
            "objects/ must be empty"
        );
        assert!(
            files_under(&self.root().join("tmp")).is_empty(),
            "tmp/ must be empty"
        );
        assert_eq!(self.rows().await, 0, "no artifact row");
    }

    async fn max_upload(
        &self,
        who: &Who,
        headers: Vec<(&'static str, String)>,
        data: &[u8],
    ) -> Resp {
        let router = self.router_with(false, 256 << 20);
        let request = upload_request(
            who,
            self.project,
            headers,
            Some(data.len()),
            Body::from(data.to_vec()),
        );
        send(&router, request).await
    }

    /// Owner upload of `data` under `name` with the default 256 MiB limit; asserts 201.
    async fn put(&self, name: &str, media: &str, data: &[u8]) -> ArtifactId {
        let mut headers = self.base_headers(name);
        headers.push(("x-olympus-media-type", media.to_owned()));
        let resp = self.max_upload(&Who::Owner, headers, data).await;
        assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
        resp.json()["artifact"]["id"]
            .as_str()
            .expect("artifact id")
            .parse::<ArtifactId>()
            .expect("artifact id is a UUID")
    }

    async fn get(&self, who: &Who, uri: &str) -> Resp {
        let router = self.router_with(false, 256 << 20);
        send(&router, get_request(who, uri)).await
    }

    fn download_uri(&self, project: ProjectId, id: impl std::fmt::Display) -> String {
        format!("/api/v1/projects/{project}/artifacts/{id}")
    }

    fn list_uri(&self, project: ProjectId, run: impl std::fmt::Display) -> String {
        format!("/api/v1/projects/{project}/runs/{run}/artifacts")
    }
}

fn apply_who(
    mut builder: axum::http::request::Builder,
    who: &Who,
    write: bool,
) -> axum::http::request::Builder {
    builder = builder.header("host", HOST);
    match who {
        Who::Owner | Who::Granted | Who::Ungranted => {
            let cookie = match who {
                Who::Owner => OWNER_COOKIE,
                Who::Granted => GRANTED_COOKIE,
                _ => UNGRANTED_COOKIE,
            };
            builder = builder.header("cookie", cookie);
            if write {
                builder = builder
                    .header("origin", "https://olympus.example.com")
                    .header("x-csrf-token", CSRF);
            }
        }
        Who::Agent(token) => {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        Who::CookieAndBearer(token) => {
            builder = builder
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", OWNER_COOKIE);
        }
        Who::Anonymous => {}
    }
    builder
}

fn upload_request(
    who: &Who,
    project: impl std::fmt::Display,
    headers: Vec<(&'static str, String)>,
    declared_length: Option<usize>,
    body: Body,
) -> Request<Body> {
    let mut builder = apply_who(
        Request::builder()
            .method("POST")
            .uri(format!("/api/v1/projects/{project}/artifacts"))
            .header("content-type", "application/octet-stream"),
        who,
        true,
    );
    for (name, value) in headers {
        builder = builder.header(name, value);
    }
    if let Some(length) = declared_length {
        builder = builder.header("content-length", length.to_string());
    }
    builder.body(body).expect("request must build")
}

fn get_request(who: &Who, uri: &str) -> Request<Body> {
    apply_who(Request::builder().method("GET").uri(uri), who, false)
        .body(Body::empty())
        .expect("request must build")
}

type HeaderCase = (&'static str, Vec<(&'static str, String)>, &'static str);

fn replace_header(headers: &mut Vec<(&'static str, String)>, name: &'static str, value: &str) {
    headers.retain(|(n, _)| *n != name);
    headers.push((name, value.to_owned()));
}

#[tokio::test]
async fn streams_to_volume_without_buffering() {
    let w = World::new().await;
    let router = w.router_with(false, 256 << 20);
    let (tx, body) = channel_body();
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("big.bin"),
        Some(33_554_432),
        body,
    );
    let handle = tokio::spawn({
        let router = router.clone();
        async move { send(&router, request).await }
    });
    let chunk = Bytes::from(vec![7_u8; 65_536]);
    let mut hasher = Sha256::new();
    for _ in 0..256 {
        hasher.update(&chunk);
        tx.send(Ok(chunk.clone())).await.expect("send chunk");
    }
    // Half of the body is on disk before the client finished sending: the handler streams.
    wait_for("bytes in tmp/ before the body ended", 5, || {
        tmp_has_bytes(w.root())
    })
    .await;
    for _ in 256..512 {
        hasher.update(&chunk);
        tx.send(Ok(chunk.clone())).await.expect("send chunk");
    }
    drop(tx);
    let resp = handle.await.expect("request task");
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
    let artifact = &resp.json()["artifact"];
    assert_eq!(artifact["size_bytes"], 33_554_432);
    assert_eq!(artifact["sha256"], hex::encode(hasher.finalize()));
    let id = artifact["id"].as_str().expect("id");
    let object = w
        .root()
        .join("objects")
        .join(format!("projects/{}/artifacts/{id}", w.project.0));
    assert_eq!(
        std::fs::metadata(&object).expect("object file").len(),
        33_554_432
    );
    assert!(files_under(&w.root().join("tmp")).is_empty());
}

#[tokio::test]
async fn oversized_upload_is_413() {
    let w = World::new().await;
    let router = w.router_with(false, 1_048_576);

    // Chunked body (no Content-Length) one byte over the limit.
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("a.bin"),
        None,
        chunked_body(1_048_577, 65_536),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::PAYLOAD_TOO_LARGE, "chunked");
    assert_eq!(resp.code(), "payload_too_large");
    w.assert_nothing_stored().await;

    // Declared length over the limit with an honest body.
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("a.bin"),
        Some(1_048_577),
        chunked_body(1_048_577, 65_536),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::PAYLOAD_TOO_LARGE, "declared");
    w.assert_nothing_stored().await;

    // Declared length over the limit is refused before any body byte is read.
    let polled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = polled.clone();
    let lazy = stream::once(async move {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok::<Bytes, std::io::Error>(Bytes::from_static(b"x"))
    });
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("a.bin"),
        Some(1_048_577),
        Body::from_stream(lazy),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::PAYLOAD_TOO_LARGE, "pre-read");
    assert!(
        !polled.load(std::sync::atomic::Ordering::SeqCst),
        "body must not be read when Content-Length exceeds the limit"
    );
    w.assert_nothing_stored().await;

    // Exactly the limit succeeds, chunked and declared.
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("exact.bin"),
        None,
        chunked_body(1_048_576, 65_536),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::CREATED, "exact chunked");
    assert_eq!(resp.json()["artifact"]["size_bytes"], 1_048_576);
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("exact2.bin"),
        Some(1_048_576),
        chunked_body(1_048_576, 65_536),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::CREATED, "exact declared");
    assert_eq!(w.rows().await, 2);
}

#[tokio::test]
async fn id_is_uuid_v7_and_stable() {
    let w = World::new().await;
    let id = w.put("stable.txt", "text/plain", b"stable bytes").await;
    assert_eq!(id.0.get_version_num(), 7);
    let list = w.get(&Who::Owner, &w.list_uri(w.project, w.run.0)).await;
    assert_eq!(list.status, StatusCode::OK);
    let listed = &list.json()["artifacts"];
    assert_eq!(listed.as_array().expect("artifacts").len(), 1);
    assert_eq!(listed[0]["id"], id.0.to_string());
    let download = w.get(&Who::Owner, &w.download_uri(w.project, id.0)).await;
    assert_eq!(download.status, StatusCode::OK);
    assert_eq!(download.body, b"stable bytes");
}

#[tokio::test]
async fn interrupted_upload_is_not_readable() {
    let w = World::new().await;
    let router = w.router_with(false, 256 << 20);
    let (tx, body) = channel_body();
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("cut.bin"),
        Some(1_048_576),
        body,
    );
    let handle = tokio::spawn(async move { send(&router, request).await });
    let chunk = Bytes::from(vec![1_u8; 65_536]);
    for _ in 0..8 {
        tx.send(Ok(chunk.clone())).await.expect("send chunk");
    }
    wait_for("partial bytes in tmp/", 5, || tmp_has_bytes(w.root())).await;
    handle.abort();
    drop(tx);
    wait_for("tmp/ to be emptied after the drop", 2, || {
        files_under(&w.root().join("tmp")).is_empty()
    })
    .await;
    assert!(files_under(&w.root().join("objects")).is_empty());
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.artifact WHERE run_id = $1")
        .bind(w.run.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .expect("count");
    assert_eq!(rows, 0);
    let list = w.get(&Who::Owner, &w.list_uri(w.project, w.run.0)).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json()["artifacts"], json!([]));
}

#[tokio::test]
async fn checksum_mismatch_is_rejected() {
    let w = World::new().await;
    let mut headers = w.base_headers("sum.txt");
    headers.push((
        "x-olympus-sha256",
        hex::encode(Sha256::digest(b"other bytes")),
    ));
    let resp = w.max_upload(&Who::Owner, headers, b"the real bytes").await;
    assert_eq!(resp.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(resp.code(), "checksum_mismatch");
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn matching_checksum_is_accepted() {
    let w = World::new().await;
    let digest = hex::encode(Sha256::digest(b"the real bytes"));
    let mut headers = w.base_headers("sum.txt");
    headers.push(("x-olympus-sha256", digest.clone()));
    let resp = w.max_upload(&Who::Owner, headers, b"the real bytes").await;
    assert_eq!(resp.status, StatusCode::CREATED);
    assert_eq!(resp.json()["artifact"]["sha256"], digest);
    assert_eq!(w.rows().await, 1);
}

#[tokio::test]
async fn swept_artifact_download_is_410() {
    let w = World::new().await;
    let id = w.put("swept.txt", "text/plain", b"swept payload").await;
    let snapshot = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT row_to_json(a)::text FROM olympus.artifact a WHERE id = $1",
        )
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .expect("row")
    };
    let before = snapshot().await;
    w.store
        .delete(&StorageKey::new(w.project, id))
        .await
        .expect("sweep");

    let gone = w.get(&Who::Owner, &w.download_uri(w.project, id.0)).await;
    assert_eq!(gone.status, StatusCode::GONE);
    assert_eq!(gone.code(), "artifact_gone");
    assert!(
        !String::from_utf8_lossy(&gone.body).contains("swept payload"),
        "no object bytes"
    );
    assert_eq!(snapshot().await, before, "row unchanged");
    for sql in [
        "UPDATE olympus.artifact SET name = 'x' WHERE id = $1",
        "DELETE FROM olympus.artifact WHERE id = $1",
    ] {
        let err = sqlx::query(sql)
            .bind(id.as_uuid())
            .execute(&w.db.app)
            .await
            .expect_err("mutation must fail");
        let code = err
            .as_database_error()
            .and_then(|e| e.code())
            .map(|c| c.to_string());
        assert_eq!(code.as_deref(), Some("42501"));
    }

    let list = w.get(&Who::Owner, &w.list_uri(w.project, w.run.0)).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json()["artifacts"][0]["id"], id.0.to_string());

    let ungranted = w
        .get(&Who::Ungranted, &w.download_uri(w.project, id.0))
        .await;
    assert_eq!(ungranted.status, StatusCode::NOT_FOUND);
    assert_eq!(ungranted.code(), "artifact_not_found");
    let other = w
        .get(&Who::Owner, &w.download_uri(w.other_project, id.0))
        .await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    assert_eq!(other.code(), "artifact_not_found");
    let never = w
        .get(&Who::Owner, &w.download_uri(w.project, new_id()))
        .await;
    assert_eq!(never.status, StatusCode::NOT_FOUND);
    assert_eq!(never.code(), "artifact_not_found");
}

#[tokio::test]
async fn owner_downloads_bytes() {
    let w = World::new().await;
    let data = b"owner download bytes";
    // The name header carries percent-encoded UTF-8.
    let mut headers = w.base_headers("my%20report%20%C3%A9.txt");
    headers.push(("x-olympus-media-type", "text/plain".to_owned()));
    let resp = w.max_upload(&Who::Owner, headers, data).await;
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
    let id = resp.json()["artifact"]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let download = w.get(&Who::Owner, &w.download_uri(w.project, &id)).await;
    assert_eq!(download.status, StatusCode::OK);
    assert_eq!(download.body, data);
    let h = &download.headers;
    let text = |name: &str| h.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let digest = hex::encode(Sha256::digest(data));
    assert_eq!(
        text("etag").as_deref(),
        Some(&*format!("\"sha256-{digest}\""))
    );
    assert_eq!(
        text("content-length").as_deref(),
        Some(&*data.len().to_string())
    );
    assert_eq!(
        text("content-type").as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(
        text("content-disposition").as_deref(),
        Some("attachment; filename*=UTF-8''my%20report%20%C3%A9.txt")
    );
    assert_eq!(text("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(text("x-olympus-media-type").as_deref(), Some("text/plain"));
}

#[tokio::test]
async fn observer_with_grant_downloads() {
    let w = World::new().await;
    let id = w.put("o.txt", "text/plain", b"observer bytes").await;
    let resp = w.get(&Who::Granted, &w.download_uri(w.project, id.0)).await;
    assert_eq!(resp.status, StatusCode::OK);
    assert_eq!(resp.body, b"observer bytes");
    let list = w.get(&Who::Granted, &w.list_uri(w.project, w.run.0)).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json()["artifacts"].as_array().expect("list").len(), 1);
}

#[tokio::test]
async fn observer_without_grant_is_404() {
    let w = World::new().await;
    let id = w.put("o.txt", "text/plain", b"hidden").await;
    let resp = w
        .get(&Who::Ungranted, &w.download_uri(w.project, id.0))
        .await;
    assert_eq!(resp.status, StatusCode::NOT_FOUND);
    assert_eq!(resp.code(), "artifact_not_found");
    let unknown = w
        .get(&Who::Ungranted, &w.download_uri(w.project, new_id()))
        .await;
    assert_eq!(unknown.status, resp.status);
    assert_eq!(unknown.json(), resp.json(), "identical to an unknown id");
}

#[tokio::test]
async fn observer_without_grant_list_is_404() {
    let w = World::new().await;
    w.put("o.txt", "text/plain", b"hidden").await;
    let resp = w
        .get(&Who::Ungranted, &w.list_uri(w.project, w.run.0))
        .await;
    assert_eq!(resp.status, StatusCode::NOT_FOUND);
    assert_eq!(resp.code(), "run_not_found");
    let unknown = w
        .get(&Who::Ungranted, &w.list_uri(w.project, new_id()))
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.json(), resp.json(), "identical to an unknown run");
    let foreign_run = w
        .get(&Who::Owner, &w.list_uri(w.project, w.other_run.0))
        .await;
    assert_eq!(foreign_run.status, StatusCode::NOT_FOUND);
    assert_eq!(foreign_run.code(), "run_not_found");
}

#[tokio::test]
async fn cross_project_download_is_404_not_403() {
    let w = World::new().await;
    let id = w.put("a.txt", "text/plain", b"project a").await;
    let resp = w
        .get(&Who::Owner, &w.download_uri(w.other_project, id.0))
        .await;
    assert_eq!(resp.status, StatusCode::NOT_FOUND);
    assert_eq!(resp.code(), "artifact_not_found");
}

#[tokio::test]
async fn agent_token_cannot_download() {
    let w = World::new().await;
    let id = w.put("a.txt", "text/plain", b"agent cannot read").await;
    let resp = w.get(&w.agent(), &w.download_uri(w.project, id.0)).await;
    assert_eq!(resp.status, StatusCode::UNAUTHORIZED);
    assert_eq!(resp.code(), "unauthenticated");
    let list = w.get(&w.agent(), &w.list_uri(w.project, w.run.0)).await;
    assert_eq!(list.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn unauthenticated_is_401() {
    let w = World::new().await;
    let id = w.put("a.txt", "text/plain", b"private").await;
    for uri in [
        w.download_uri(w.project, id.0),
        w.list_uri(w.project, w.run.0),
    ] {
        let resp = w.get(&Who::Anonymous, &uri).await;
        assert_eq!(resp.status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(resp.code(), "unauthenticated", "{uri}");
    }
    let resp = w
        .max_upload(&Who::Anonymous, w.base_headers("x.txt"), b"data")
        .await;
    assert_eq!(resp.status, StatusCode::UNAUTHORIZED);
    assert_eq!(resp.code(), "unauthenticated");
    assert_eq!(w.rows().await, 1);
}

#[tokio::test]
async fn observer_cannot_upload() {
    let w = World::new().await;
    let resp = w
        .max_upload(&Who::Granted, w.base_headers("x.txt"), b"data")
        .await;
    assert_eq!(resp.status, StatusCode::FORBIDDEN);
    assert_eq!(resp.code(), "forbidden");
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn agent_token_for_other_run_cannot_upload() {
    let w = World::new().await;
    // Header names a run of another project.
    let mut headers = w.base_headers("x.txt");
    replace_header(&mut headers, "x-olympus-run-id", &w.other_run.0.to_string());
    let resp = w.max_upload(&w.agent(), headers, b"data").await;
    assert_eq!(resp.status, StatusCode::FORBIDDEN);
    assert_eq!(resp.code(), "forbidden");
    // Path names another project while the header names the token's run.
    let router = w.router_with(false, 256 << 20);
    let request = upload_request(
        &w.agent(),
        w.other_project,
        w.base_headers("x.txt"),
        Some(4),
        Body::from("data"),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::FORBIDDEN);
    assert_eq!(resp.code(), "forbidden");
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn agent_token_upload_needs_no_csrf_or_access() {
    let w = World::new().await;
    // Production configuration: Cloudflare Access is enforced for humans only.
    let router = w.router_with(true, 256 << 20);
    let request = upload_request(
        &w.agent(),
        w.project,
        w.base_headers("agent.txt"),
        Some(5),
        Body::from("bytes"),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
    assert_eq!(w.rows().await, 1);
}

#[tokio::test]
async fn owner_upload_requires_csrf_and_origin() {
    let w = World::new().await;
    // Development configuration: the session is valid, Origin and CSRF are absent.
    let router = w.router_with(false, 256 << 20);
    let mut builder = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/projects/{}/artifacts", w.project))
        .header("host", HOST)
        .header("cookie", OWNER_COOKIE)
        .header("content-type", "application/octet-stream")
        .header("content-length", "4");
    for (name, value) in w.base_headers("x.txt") {
        builder = builder.header(name, value);
    }
    let resp = send(&router, builder.body(Body::from("data")).expect("request")).await;
    assert_eq!(resp.status, StatusCode::FORBIDDEN);
    assert_eq!(resp.code(), "csrf_failed");

    // Production configuration: the same owner request without the Access token.
    let router = w.router_with(true, 256 << 20);
    let request = upload_request(
        &Who::Owner,
        w.project,
        w.base_headers("x.txt"),
        Some(4),
        Body::from("data"),
    );
    let resp = send(&router, request).await;
    assert_eq!(resp.status, StatusCode::UNAUTHORIZED);
    assert_eq!(resp.code(), "access_token_required");
    w.assert_nothing_stored().await;

    // Positive control: with Origin and CSRF (development configuration) the upload is sealed.
    let resp = w
        .max_upload(&Who::Owner, w.base_headers("x.txt"), b"data")
        .await;
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
}

#[tokio::test]
async fn upload_with_cookie_and_bearer_is_400() {
    let w = World::new().await;
    let resp = w
        .max_upload(
            &Who::CookieAndBearer(w.token()),
            w.base_headers("x.txt"),
            b"data",
        )
        .await;
    assert_eq!(resp.status, StatusCode::BAD_REQUEST);
    assert_eq!(resp.code(), "ambiguous_credentials");
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn agent_upload_with_stale_fence_is_409() {
    let w = World::new().await;
    let old_token = w.token();
    sqlx::query(
        "UPDATE olympus.step SET lease_expires_at = now() - interval '1 second' WHERE id = $1",
    )
    .bind(w.claim.step_id.as_uuid())
    .execute(&w.db.admin)
    .await
    .expect("expire lease");
    assert!(
        !reclaim_expired(
            &w.db.app,
            &SystemClock,
            "reclaimer",
            &ClaimConfig::default()
        )
        .await
        .expect("reclaim")
        .is_empty()
    );
    // The other project's ready step may be claimed first; keep claiming until
    // the reclaimed step of this project comes back.
    let mut second = None;
    for _ in 0..3 {
        let claim = claim_next(
            &w.db.app,
            &SystemClock,
            "new-worker",
            &ClaimConfig::default(),
        )
        .await
        .expect("claim")
        .expect("re-claim");
        if claim.step_id == w.claim.step_id {
            second = Some(claim);
            break;
        }
    }
    let second = second.expect("the reclaimed step must be claimed again");
    assert_eq!(second.step_id, w.claim.step_id);
    let resp = w
        .max_upload(&Who::Agent(old_token), w.base_headers("x.txt"), b"data")
        .await;
    assert_eq!(resp.status, StatusCode::CONFLICT);
    assert_eq!(resp.code(), "stale_fence");
    w.assert_nothing_stored().await;

    let fresh = mint_agent_token(
        &AGENT_KEY,
        second.attempt_id,
        second.fencing_token,
        Utc::now() + Duration::minutes(5),
    );
    let resp = w
        .max_upload(&Who::Agent(fresh), w.base_headers("x.txt"), b"data")
        .await;
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
}

#[tokio::test]
async fn agent_upload_mismatched_attempt_or_step_header_is_403() {
    let w = World::new().await;
    for header in ["x-olympus-attempt-id", "x-olympus-step-id"] {
        let mut headers = w.base_headers("x.txt");
        headers.push((header, new_id().to_string()));
        let resp = w.max_upload(&w.agent(), headers, b"data").await;
        assert_eq!(resp.status, StatusCode::FORBIDDEN, "{header}");
        assert_eq!(resp.code(), "forbidden", "{header}");
    }
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn agent_upload_binds_attempt_and_step_from_token() {
    let w = World::new().await;
    // No attempt or step header: both come from the token.
    let resp = w
        .max_upload(&w.agent(), w.base_headers("bound.txt"), b"data")
        .await;
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
    let artifact = &resp.json()["artifact"];
    assert_eq!(artifact["attempt_id"], w.claim.attempt_id.0.to_string());
    assert_eq!(artifact["step_id"], w.claim.step_id.0.to_string());
    assert_eq!(artifact["run_id"], w.run.0.to_string());
    assert_eq!(artifact["project_id"], w.project.0.to_string());
    let row = sqlx::query("SELECT attempt_id, step_id, created_by FROM olympus.artifact")
        .fetch_one(&w.db.admin)
        .await
        .expect("row");
    assert_eq!(AttemptId(row.get("attempt_id")), w.claim.attempt_id);
    assert_eq!(StepId(row.get("step_id")), w.claim.step_id);

    // Matching headers are accepted and change nothing.
    let mut headers = w.base_headers("bound2.txt");
    headers.push(("x-olympus-attempt-id", w.claim.attempt_id.0.to_string()));
    headers.push(("x-olympus-step-id", w.claim.step_id.0.to_string()));
    let resp = w.max_upload(&w.agent(), headers, b"data").await;
    assert_eq!(resp.status, StatusCode::CREATED, "{:?}", resp.body);
    assert_eq!(
        resp.json()["artifact"]["attempt_id"],
        w.claim.attempt_id.0.to_string()
    );
}

#[tokio::test]
async fn agent_upload_rate_limit() {
    let w = World::new().await;
    let router = w.router_with(false, 256 << 20);
    let token = w.token();
    let requests = (0..61).map(|i| {
        let router = router.clone();
        let request = upload_request(
            &Who::Agent(token.clone()),
            w.project,
            w.base_headers(&format!("rate-{i}.txt")),
            Some(4),
            Body::from("data"),
        );
        async move { send(&router, request).await }
    });
    let responses = futures::future::join_all(requests).await;
    let created = responses
        .iter()
        .filter(|r| r.status == StatusCode::CREATED)
        .count();
    let limited: Vec<&Resp> = responses
        .iter()
        .filter(|r| r.status == StatusCode::TOO_MANY_REQUESTS)
        .collect();
    assert_eq!(created + limited.len(), 61, "only 201 or 429 expected");
    assert!(created >= 60, "burst of 60 is allowed, got {created}");
    assert!(!limited.is_empty(), "the 61st rapid upload is limited");
    assert!(limited[0].headers.get("retry-after").is_some());
}

#[tokio::test]
async fn upload_header_validation() {
    let w = World::new().await;
    let valid = w.base_headers("x.txt");
    let drop_header = |name: &str| -> Vec<(&'static str, String)> {
        valid.iter().filter(|(n, _)| *n != name).cloned().collect()
    };
    let with = |name: &'static str, value: &str| {
        let mut headers = valid.clone();
        headers.push((name, value.to_owned()));
        headers
    };
    let mut cases: Vec<HeaderCase> = vec![
        (
            "missing run",
            drop_header("x-olympus-run-id"),
            "missing_header",
        ),
        (
            "missing name",
            drop_header("x-olympus-artifact-name"),
            "missing_header",
        ),
        (
            "sha uppercase",
            with("x-olympus-sha256", &"A".repeat(64)),
            "invalid_header",
        ),
        (
            "sha short",
            with("x-olympus-sha256", &"a".repeat(63)),
            "invalid_header",
        ),
        (
            "sha non-hex",
            with("x-olympus-sha256", &"g".repeat(64)),
            "invalid_header",
        ),
        (
            "step not uuid",
            with("x-olympus-step-id", "nope"),
            "invalid_header",
        ),
        (
            "attempt not uuid",
            with("x-olympus-attempt-id", "nope"),
            "invalid_header",
        ),
    ];
    let mut bad_run = valid.clone();
    replace_header(&mut bad_run, "x-olympus-run-id", "not-a-uuid");
    cases.push(("run not uuid", bad_run, "invalid_header"));
    for (label, headers, code) in cases {
        let resp = w.max_upload(&Who::Owner, headers, b"data").await;
        assert_eq!(resp.status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(resp.code(), code, "{label}");
    }
    w.assert_nothing_stored().await;

    let list = w
        .get(&Who::Owner, &w.list_uri(w.project, "not-a-uuid"))
        .await;
    assert_eq!(list.status, StatusCode::NOT_FOUND);
    for uri in [
        format!("/api/v1/projects/not-a-uuid/artifacts/{}", new_id()),
        format!("/api/v1/projects/{}/artifacts/not-a-uuid", w.project),
        format!("/api/v1/projects/not-a-uuid/runs/{}/artifacts", w.run),
    ] {
        let resp = w.get(&Who::Owner, &uri).await;
        assert_eq!(resp.status, StatusCode::NOT_FOUND, "{uri}");
    }
    let router = w.router_with(false, 256 << 20);
    let request = upload_request(
        &Who::Owner,
        "not-a-uuid",
        w.base_headers("x.txt"),
        Some(4),
        Body::from("data"),
    );
    assert_eq!(send(&router, request).await.status, StatusCode::NOT_FOUND);
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn path_traversal_in_name_is_rejected() {
    let w = World::new().await;
    for name in [
        "..%2Fx", "a%2Fb", "a%5Cb", "..", ".", "%2e%2e", "%00", "a%00b", "%FF",
    ] {
        let resp = w
            .max_upload(&Who::Owner, w.base_headers(name), b"data")
            .await;
        assert_eq!(resp.status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert_eq!(resp.code(), "invalid_name", "{name}");
    }
    w.assert_nothing_stored().await;
}

#[tokio::test]
async fn path_traversal_in_id_is_404() {
    let w = World::new().await;
    w.put("a.txt", "text/plain", b"data").await;
    for id in ["..%2f..%2fetc%2fpasswd", "../", "..", "%2e%2e%2f"] {
        let resp = w
            .get(
                &Who::Owner,
                &format!("/api/v1/projects/{}/artifacts/{id}", w.project),
            )
            .await;
        assert_eq!(resp.status, StatusCode::NOT_FOUND, "{id}");
    }
}

#[tokio::test]
async fn response_never_contains_storage_location() {
    let w = World::new().await;
    let root = w.root().to_string_lossy().into_owned();
    let mut seen: Vec<(String, Resp)> = Vec::new();

    let mut headers = w.base_headers("loc.txt");
    headers.push(("x-olympus-media-type", "text/plain".to_owned()));
    let uploaded = w.max_upload(&Who::Owner, headers, b"plain payload").await;
    assert_eq!(uploaded.status, StatusCode::CREATED);
    let id = uploaded.json()["artifact"]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    seen.push(("upload".into(), uploaded));
    seen.push((
        "download".into(),
        w.get(&Who::Owner, &w.download_uri(w.project, &id)).await,
    ));
    seen.push((
        "list".into(),
        w.get(&Who::Owner, &w.list_uri(w.project, w.run.0)).await,
    ));
    seen.push((
        "not found".into(),
        w.get(&Who::Owner, &w.download_uri(w.project, new_id()))
            .await,
    ));
    let bad = w
        .max_upload(&Who::Owner, w.base_headers(".."), b"data")
        .await;
    seen.push(("invalid name".into(), bad));
    w.store
        .delete(&StorageKey::new(w.project, id.parse().expect("id")))
        .await
        .expect("sweep");
    seen.push((
        "gone".into(),
        w.get(&Who::Owner, &w.download_uri(w.project, &id)).await,
    ));

    for (label, resp) in seen {
        let body = String::from_utf8_lossy(&resp.body).into_owned();
        let headers = format!("{:?}", resp.headers);
        for needle in ["projects/", "storage_key", root.as_str()] {
            assert!(!body.contains(needle), "{label} body leaks {needle}");
            assert!(!headers.contains(needle), "{label} headers leak {needle}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Coordinated backup and restore of metadata and files (T8, AC-08, ARCH-31).
//
// Recorded volume recovery procedure (the order this test runs it):
//   1. Stop writes (the test performs no uploads between steps 2 and 3, except one deliberate
//      "late" upload that models a write racing the backup).
//   2. `pg_dump --format=custom` the database (after `storage::audit::write_checkpoint`).
//   3. Copy `objects/` to the backup directory. The dump is taken FIRST and the files SECOND, so
//      the backed-up files are a superset of the dumped rows: a file without a row is harmless
//      (unreadable, sweepable), a row without a file would be data loss.
//   4. Restore the dump with `pg_restore` into a fresh, prepared database.
//   5. Copy `objects/` from the backup directory into a fresh volume.
//   6. Run `verify` for every artifact row and report counts of rows, files and mismatches.
// Tests use temporary directories, never a real PVC.
// ---------------------------------------------------------------------------------------------

fn pg_bin(name: &str) -> PathBuf {
    std::env::var_os("OLYMPUS_TEST_PG_BIN_DIR")
        .map_or_else(|| PathBuf::from(name), |dir| PathBuf::from(dir).join(name))
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create backup dir");
    for entry in std::fs::read_dir(from).expect("read dir").flatten() {
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), &dest).expect("copy file");
        }
    }
}

#[tokio::test]
async fn backup_and_restore_artifacts() {
    use olympus_postgres::{storage::audit, storage::audit::AuditVerification, storage::roles};
    let db = TestDb::fresh().await;
    let s = scope(&db).await;
    let (source_dir, source) = store().await;
    let clock = clock();

    let kib = 1024_usize;
    let sizes = [0, 1, kib, 1024 * kib, 5 * 1024 * kib];
    let mut expected: Vec<(ArtifactId, Vec<u8>)> = Vec::new();
    for (i, size) in sizes.iter().enumerate() {
        let data: Vec<u8> = (0..*size)
            .map(|b| u8::try_from((b * 31 + i * 7) % 251).unwrap())
            .collect();
        let view = upload(
            &db.app,
            &source,
            &clock,
            meta(&s, &format!("a{i}.bin")),
            body(&data),
            PutLimits {
                max_bytes: 8 << 20,
                expected_sha256: None,
            },
        )
        .await
        .expect("upload");
        expected.push((view.id, data));
    }

    let checkpoint = audit::write_checkpoint(&db.app, &clock)
        .await
        .expect("checkpoint");

    // Step 2: dump FIRST.
    let work = TempDir::new().expect("work dir");
    let dump = work.path().join("backup.dump");
    let output = std::process::Command::new(pg_bin("pg_dump"))
        .arg("--format=custom")
        .arg("--file")
        .arg(&dump)
        .arg(db.url_for("postgres", &db.name))
        .output()
        .expect("pg_dump 18 not found: install PostgreSQL 18 client tools or set OLYMPUS_TEST_PG_BIN_DIR");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let dump_finished = std::time::SystemTime::now();

    // A write racing the backup: lands after the dump, before the file copy.
    let late = upload(
        &db.app,
        &source,
        &clock,
        meta(&s, "late.bin"),
        body(b"written after the dump"),
        limits(),
    )
    .await
    .expect("late upload");

    // Step 3: copy files SECOND, so files are a superset of the dumped rows.
    let backup_objects = work.path().join("objects-backup");
    copy_tree(&source_dir.path().join("objects"), &backup_objects);
    let copy_finished = std::time::SystemTime::now();
    assert!(
        dump_finished <= copy_finished,
        "dump must be taken before the files are copied"
    );
    let backed_up = files_under(&backup_objects);
    assert!(
        backed_up
            .iter()
            .any(|p| p.ends_with(StorageKey::new(s.project, late.id).as_str())),
        "files copied after the dump must include writes that raced it (superset of rows)"
    );

    // Disaster: delete the database and the volume.
    let source_name = db.name.clone();
    db.app.close().await;
    let cluster = sqlx::PgPool::connect(&db.url_for("postgres", "postgres"))
        .await
        .expect("connect cluster database");
    sqlx::query(&format!("DROP DATABASE {source_name} WITH (FORCE)"))
        .execute(&cluster)
        .await
        .expect("drop source database");
    drop(source_dir);

    // Step 4: restore into a fresh prepared database.
    let target = format!("restore_{source_name}");
    sqlx::query(&format!("CREATE DATABASE {target}"))
        .execute(&cluster)
        .await
        .expect("create restore database");
    let url = db.url_for("postgres", &target);
    let output = std::process::Command::new(pg_bin("pg_restore"))
        .arg("--exit-on-error")
        .arg(format!("--dbname={url}"))
        .arg(&dump)
        .output()
        .expect("pg_restore 18 not found: install PostgreSQL 18 client tools or set OLYMPUS_TEST_PG_BIN_DIR");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let restored = sqlx::PgPool::connect(&url).await.expect("connect restored");
    roles::bootstrap_database(&restored, &target)
        .await
        .expect("prepare restored database");

    // Step 5: copy files into a fresh volume.
    let fresh_dir = TempDir::new().expect("fresh volume");
    copy_tree(&backup_objects, &fresh_dir.path().join("objects"));
    let fresh = PvcStore::open(fresh_dir.path().to_path_buf())
        .await
        .expect("open fresh volume");

    // Step 6: verify every row.
    let rows: Vec<(uuid::Uuid, uuid::Uuid)> =
        sqlx::query_as("SELECT id, project_id FROM olympus.artifact ORDER BY id")
            .fetch_all(&restored)
            .await
            .expect("restored rows");
    let files = files_under(&fresh_dir.path().join("objects")).len();
    let mut mismatches = 0_usize;
    let mut missing = 0_usize;
    for (id, project) in &rows {
        let (id, project) = (ArtifactId(*id), ProjectId(*project));
        match verify(&restored, &fresh, project, id).await {
            Ok(()) => {}
            Err(ArtifactError::Gone) => missing += 1,
            Err(_) => mismatches += 1,
        }
        if let Some((_, data)) = expected.iter().find(|(e, _)| *e == id) {
            let (_, stream) = open(&restored, &fresh, project, id)
                .await
                .expect("open restored artifact");
            assert_eq!(&read_all(stream).await, data, "bytes of {id:?}");
        }
    }
    println!(
        "backup_and_restore_artifacts: rows={} files={} mismatches={mismatches} rows_without_file={missing}",
        rows.len(),
        files
    );
    assert_eq!(rows.len(), expected.len(), "late row is not in the dump");
    assert!(
        rows.iter().all(|(id, _)| *id != late.id.0),
        "late artifact must not be in the dump"
    );
    assert_eq!(missing, 0, "rows without a file");
    assert_eq!(mismatches, 0, "checksum mismatches");
    assert!(files >= rows.len(), "files must be a superset of rows");
    assert!(matches!(
        audit::verify(&restored, checkpoint.checkpoint_date)
            .await
            .expect("audit verify"),
        AuditVerification::Ok { .. }
    ));
    restored.close().await;
    sqlx::query(&format!("DROP DATABASE {target} WITH (FORCE)"))
        .execute(&cluster)
        .await
        .expect("drop restore database");
}
