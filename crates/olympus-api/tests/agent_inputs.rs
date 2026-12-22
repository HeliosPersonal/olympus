//! Acceptance tests for the input route of an agent Job and the runner's HTTP client (AC-04, T4).
//!
//! The client talks to the real router on a local socket with a disposable PostgreSQL
//! (`OLYMPUS_TEST_DATABASE_URL`) and a PVC store.

// reason: test code may read the environment and spawn its servers
#![allow(clippy::disallowed_methods)]

use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::{
    agent::ports::{AgentApi, ArtifactSinkError, AttemptArtifacts},
    artifacts::{
        NewArtifact,
        store::{ArtifactStore, PutLimits},
    },
    execution::{Claim, WorkQueue},
};
use olympus_domain::{
    agent_token::mint_agent_token,
    artifacts::key::StorageKey,
    clock::Clock,
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId},
    storage::claims::ClaimConfig,
    workflow::step_result::ArtifactRef,
};
use olympus_integrations::agent::http_api::{AttemptScope, HttpAgentApi};
use olympus_postgres::PgExecution;
use olympus_testkit::{
    ManualClock, PvcStore, TestDb, artifact_service::upload, fixtures::insert_ready_steps, new_id,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::{io::AsyncReadExt, net::TcpListener};
use tower::ServiceExt;
use uuid::Uuid;

const KEY: [u8; 32] = [42; 32];
const FAKE_TOKEN: &str = "fake-agent-token-0123456789abcdef";
const FIVE_MIB: usize = 5 * 1024 * 1024;

fn start() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

/// A body that does not repeat in the size of a chunk.
fn body_of(size: usize) -> Vec<u8> {
    (0..size).map(|index| (index % 251) as u8).collect()
}

/// A router on a local socket, stopped when dropped.
struct Server {
    address: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    /// `router` gets the address, because the real one checks its `Host`.
    async fn start(router: impl FnOnce(SocketAddr) -> Router) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        Self::on(listener, router(address))
    }

    fn on(listener: TcpListener, router: Router) -> Self {
        let address = listener.local_addr().expect("address");
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.expect("serve");
        });
        Self { address, task }
    }

    fn url(&self) -> String {
        format!("http://{}", self.address)
    }
}

/// Two projects with one claimed step each and a sealed artifact store.
struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    store: Arc<PvcStore>,
    claim: Claim,
    other: Claim,
    scratch: TempDir,
}

impl World {
    async fn new() -> Self {
        let db = TestDb::fresh().await;
        let clock = Arc::new(ManualClock::new(start()));
        let queue = PgExecution::new(db.app.clone(), clock.clone());
        let mut claims = Vec::new();
        for _ in 0..2 {
            insert_ready_steps(&db, 1, start()).await;
            let claim = queue.claim_next("t4-test", &ClaimConfig::default()).await;
            claims.push(claim.expect("claim").expect("a ready step"));
        }
        let scratch = TempDir::new().expect("scratch directory");
        let store = PvcStore::open(scratch.path().join("store")).await;
        let [claim, other] = claims.try_into().expect("two claims");
        Self {
            db,
            clock,
            store: Arc::new(store.expect("open the store")),
            claim,
            other,
            scratch,
        }
    }

    /// The real router for requests to `host`.
    fn router(&self, host: &str) -> Router {
        let config = AuthConfig::from_lookup(|name| match name {
            "OLYMPUS_ENV" => Some("development".to_owned()),
            "OLYMPUS_ALLOWED_HOSTS" => Some(host.to_owned()),
            "OLYMPUS_AGENT_TOKEN_KEY" => Some(STANDARD.encode(KEY)),
            _ => None,
        })
        .expect("a valid configuration");
        let state = AppState::new(self.db.app.clone(), self.clock.clone())
            .with_artifacts(self.store.clone(), 16 << 20);
        build_router_with_auth(state, config)
    }

    fn token(&self, claim: &Claim) -> String {
        let expires = self.clock.now() + TimeDelta::hours(1);
        mint_agent_token(&KEY, claim.attempt_id, claim.fencing_token, expires)
    }

    /// Seals an artifact in the project of `claim`.
    async fn seal(&self, claim: &Claim, name: &str, content: &[u8]) -> ArtifactRef {
        let meta = NewArtifact {
            project_id: claim.project_id,
            run_id: claim.run_id,
            step_id: None,
            attempt_id: None,
            name: name.to_owned(),
            media_type: "application/x-git-bundle".to_owned(),
            created_by: Actor::System,
        };
        let chunk: Result<Bytes, std::io::Error> = Ok(Bytes::copy_from_slice(content));
        let limits = PutLimits {
            max_bytes: 16 << 20,
            expected_sha256: None,
        };
        let sealed = upload(
            &self.db.app,
            self.store.as_ref(),
            self.clock.as_ref(),
            meta,
            Box::pin(futures::stream::iter([chunk])),
            limits,
        )
        .await
        .expect("seal an artifact");
        ArtifactRef {
            artifact_id: sealed.id,
            name: name.to_owned(),
        }
    }

    /// Records the Job of `claim` with these inputs.
    async fn declare(&self, claim: &Claim, inputs: &[ArtifactId]) {
        let (account, grant) = (new_id(), new_id());
        let project = claim.project_id.as_uuid();
        sqlx::query(
            "INSERT INTO olympus.provider_account (id, project_id, name, client, billing_mode, \
             concurrency_limit, secret_ref, created_at, updated_at) \
             VALUES ($1, $2, 'main', 'claude_code', 'subscription', 1, 'olympus-provider-main', \
             $3, $3)",
        )
        .bind(account)
        .bind(project)
        .bind(start())
        .execute(&self.db.admin)
        .await
        .expect("insert an account");
        sqlx::query(
            "INSERT INTO olympus.execution_grant (id, project_id, namespace, roles, expires_at, \
             created_by, created_at) \
             VALUES ($1, $2, 'olympus-agents', '{developer}', $4, 'test', $3)",
        )
        .bind(grant)
        .bind(project)
        .bind(start())
        .bind(start() + TimeDelta::hours(1))
        .execute(&self.db.admin)
        .await
        .expect("insert a grant");
        let inputs: Vec<Uuid> = inputs.iter().map(|input| input.as_uuid()).collect();
        sqlx::query(
            "INSERT INTO olympus.agent_job (attempt_id, project_id, run_id, step_id, account_id, \
             grant_id, role, namespace, operation_key, job_name, egress_revision, \
             input_artifact_ids, state, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, 'developer', 'olympus-agents', 'key', 'job', 1, $7, \
             'submitted', $8, $8)",
        )
        .bind(claim.attempt_id.as_uuid())
        .bind(project)
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(account)
        .bind(grant)
        .bind(inputs)
        .bind(start())
        .execute(&self.db.admin)
        .await
        .expect("insert a Job row");
    }

    fn dest(&self, name: &str) -> std::path::PathBuf {
        self.scratch.path().join(name)
    }
}

fn scope_of(claim: &Claim) -> AttemptScope {
    AttemptScope {
        project_id: claim.project_id,
        run_id: claim.run_id,
        step_id: claim.step_id,
        attempt_id: claim.attempt_id,
    }
}

fn input_path(attempt: impl std::fmt::Display, artifact: impl std::fmt::Display) -> String {
    format!("/api/v1/agent/attempts/{attempt}/inputs/{artifact}")
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn code(&self) -> String {
        let body: Value = serde_json::from_slice(&self.body).expect("an error body");
        body["error"]["code"].as_str().expect("a code").to_owned()
    }
}

const HOST: &str = "olympus.example.com";

async fn send(router: &Router, method: &str, uri: &str, token: &str) -> Answer {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, HOST)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .expect("a request");
    let response = router.clone().oneshot(request).await.expect("a response");
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.expect("a body");
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: body.to_vec(),
    }
}

async fn refused(router: &Router, uri: &str, token: &str, status: StatusCode, code: &str) {
    let answer = send(router, "GET", uri, token).await;
    assert_eq!(answer.status, status, "{uri}");
    assert_eq!(answer.code(), code, "{uri}");
}

#[tokio::test]
async fn runner_client_works_against_the_real_router() {
    let world = World::new().await;
    let claim = &world.claim;
    let content = body_of(FIVE_MIB);
    let input = world.seal(claim, "workspace.bundle", &content).await;
    let undeclared = world.seal(claim, "undeclared.txt", b"mine").await;
    let foreign = world.seal(&world.other, "foreign.txt", b"theirs").await;
    let gone = world.seal(claim, "gone.txt", b"gone").await;
    let unknown = ArtifactId(new_id());
    world
        .declare(
            claim,
            &[input.artifact_id, foreign.artifact_id, gone.artifact_id],
        )
        .await;

    let server = Server::start(|address| world.router(&address.to_string())).await;
    let client = HttpAgentApi::new(&server.url(), world.token(claim), scope_of(claim))
        .expect("a client")
        .with_retry_delays(Vec::new());
    let dest = world.dest("downloaded");
    client
        .download_input(&input, &dest)
        .await
        .expect("download the input");
    assert!(std::fs::read(&dest).expect("downloaded") == content);

    let name = "r\u{e9}sum\u{e9} 1.txt";
    let stored = client
        .put(name, "text/plain", content.clone())
        .await
        .expect("upload");
    assert_eq!(stored.name, name);
    let row: (String, String, Uuid, Uuid, Vec<u8>, i64) = sqlx::query_as(
        "SELECT name, media_type, step_id, attempt_id, sha256, size_bytes FROM olympus.artifact \
         WHERE id = $1",
    )
    .bind(stored.artifact_id.as_uuid())
    .fetch_one(&world.db.admin)
    .await
    .expect("read the artifact");
    assert_eq!(
        row,
        (
            name.to_owned(),
            "text/plain".to_owned(),
            claim.step_id.as_uuid(),
            claim.attempt_id.as_uuid(),
            Sha256::digest(&content).to_vec(),
            i64::try_from(FIVE_MIB).expect("a size"),
        )
    );
    let missing = client
        .download_input(&undeclared, &world.dest("undeclared"))
        .await;
    assert!(
        matches!(missing, Err(ArtifactSinkError::Adapter(_))),
        "{missing:?}"
    );
    assert!(!world.dest("undeclared").exists());

    // The same route without the client.
    let router = world.router(HOST);
    let token = world.token(claim);
    let uri = |artifact| input_path(claim.attempt_id, artifact);
    let answer = send(&router, "GET", &uri(input.artifact_id), &token).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(answer.body == content);
    let digest = hex::encode(Sha256::digest(&content));
    for (header, value) in [
        ("etag", format!("\"sha256-{digest}\"")),
        ("content-length", FIVE_MIB.to_string()),
        ("content-type", "application/octet-stream".to_owned()),
        ("x-content-type-options", "nosniff".to_owned()),
        (
            "x-olympus-media-type",
            "application/x-git-bundle".to_owned(),
        ),
        (
            "content-disposition",
            "attachment; filename*=UTF-8''workspace.bundle".to_owned(),
        ),
    ] {
        assert_eq!(answer.headers[header], value.as_str(), "{header}");
    }

    let mut bodies = Vec::new();
    for artifact in [undeclared.artifact_id, foreign.artifact_id, unknown] {
        let answer = send(&router, "GET", &uri(artifact), &token).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert_eq!(answer.code(), "artifact_not_found");
        bodies.push(answer.body);
    }
    let malformed = input_path(claim.attempt_id, "not-an-id");
    let answer = send(&router, "GET", &malformed, &token).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    bodies.push(answer.body);
    assert!(bodies.windows(2).all(|pair| pair[0] == pair[1]));

    let key = StorageKey::new(claim.project_id, gone.artifact_id);
    world.store.delete(&key).await.expect("sweep the object");
    let uri_gone = uri(gone.artifact_id);
    refused(
        &router,
        &uri_gone,
        &token,
        StatusCode::GONE,
        "artifact_gone",
    )
    .await;

    let unauthenticated = StatusCode::UNAUTHORIZED;
    let theirs = world.token(&world.other);
    let ours = uri(input.artifact_id);
    refused(&router, &ours, &theirs, unauthenticated, "unauthenticated").await;
    let bad = input_path("not-an-attempt", input.artifact_id);
    refused(&router, &bad, &token, unauthenticated, "unauthenticated").await;

    world.clock.advance(TimeDelta::seconds(31));
    let queue = PgExecution::new(world.db.app.clone(), world.clock.clone());
    queue
        .reclaim_expired("t4-test", &ClaimConfig::default())
        .await
        .expect("reclaim");
    refused(&router, &ours, &token, StatusCode::CONFLICT, "stale_fence").await;
}

#[tokio::test]
async fn job_token_opens_nothing_else() {
    let world = World::new().await;
    let claim = &world.claim;
    let input = world.seal(claim, "workspace.bundle", b"bundle").await;
    world.declare(claim, &[input.artifact_id]).await;
    let router = world.router(HOST);
    let token = world.token(claim);
    let uri = input_path(claim.attempt_id, input.artifact_id);
    let answer = send(&router, "GET", &uri, &token).await;
    assert_eq!(answer.status, StatusCode::OK, "the token is good");

    let project = format!("/api/v1/projects/{}", claim.project_id);
    for uri in [
        format!("{project}/runs/{}", claim.run_id),
        format!("{project}/artifacts/{}", input.artifact_id),
        format!("{project}/runs/{}/artifacts", claim.run_id),
        format!("{project}/tasks"),
    ] {
        let answer = send(&router, "GET", &uri, &token).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    let tool = format!("/api/v1/agent/attempts/{}/tools/git_push", claim.attempt_id);
    let answer = send(&router, "POST", &tool, &token).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "no tool route exists");
}

#[tokio::test]
async fn input_route_is_rate_limited() {
    let world = World::new().await;
    let claim = &world.claim;
    let uri = input_path(claim.attempt_id, new_id());

    // One attempt has 60 requests at once, before the 100 of its address run out.
    let router = world.router(HOST);
    let token = world.token(claim);
    let mut served = 0;
    let limited = loop {
        let answer = send(&router, "GET", &uri, &token).await;
        if answer.status == StatusCode::TOO_MANY_REQUESTS {
            break answer;
        }
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        served += 1;
        assert!(served < 95, "the attempt is limited");
    };
    assert!(served >= 60, "{served} requests were served");
    assert_eq!(limited.code(), "rate_limited");
    assert!(limited.headers.contains_key(header::RETRY_AFTER));

    // A wrong token uses up the requests of its address.
    let router = world.router(HOST);
    let mut statuses = Vec::new();
    for _ in 0..300 {
        let answer = send(&router, "GET", &uri, "v1.fake").await;
        statuses.push(answer.status);
        if answer.status == StatusCode::TOO_MANY_REQUESTS {
            break;
        }
    }
    assert_eq!(statuses[0], StatusCode::UNAUTHORIZED);
    assert_eq!(statuses.last(), Some(&StatusCode::TOO_MANY_REQUESTS));
}

fn fake_scope() -> AttemptScope {
    AttemptScope {
        project_id: ProjectId(new_id()),
        run_id: RunId(new_id()),
        step_id: StepId(new_id()),
        attempt_id: AttemptId(new_id()),
    }
}

fn client_of(url: &str, delays: &[u64]) -> HttpAgentApi {
    HttpAgentApi::new(url, FAKE_TOKEN.to_owned(), fake_scope())
        .expect("a client")
        .with_retry_delays(delays.iter().copied().map(Duration::from_millis).collect())
}

fn an_input() -> ArtifactRef {
    ArtifactRef {
        artifact_id: ArtifactId(new_id()),
        name: "workspace.bundle".to_owned(),
    }
}

/// Answers the calls in turn and keeps the last answer; counts the calls.
async fn scripted(
    answers: impl Fn(usize) -> Response + Clone + Send + Sync + 'static,
) -> (Server, Arc<Mutex<usize>>) {
    let count = Arc::new(Mutex::new(0));
    let seen = count.clone();
    let server = Server::start(|_| {
        Router::new().fallback(move |request: Request| {
            let (answers, seen) = (answers.clone(), seen.clone());
            async move {
                let sent = to_bytes(request.into_body(), usize::MAX).await;
                sent.expect("the request body");
                let mut seen = seen.lock().expect("count lock");
                *seen += 1;
                answers(*seen)
            }
        })
    })
    .await;
    (server, count)
}

fn calls(count: &Mutex<usize>) -> usize {
    *count.lock().expect("count lock")
}

fn stored() -> Response {
    let body = json!({"artifact": {"id": new_id(), "name": "a.txt"}});
    (StatusCode::CREATED, axum::Json(body)).into_response()
}

fn error_code(status: StatusCode, code: &str) -> Response {
    let body = json!({"error": {"code": code, "message": code}});
    (status, axum::Json(body)).into_response()
}

fn assert_adapter<T: std::fmt::Debug>(result: Result<T, ArtifactSinkError>, label: &str) {
    match result {
        Err(error @ ArtifactSinkError::Adapter(_)) => assert_no_token(&error),
        other => panic!("{label}: {other:?}"),
    }
}

/// Neither the text nor the sources name the token.
fn assert_no_token(error: &ArtifactSinkError) {
    let mut told = format!("{error} {error:?}");
    let mut source = std::error::Error::source(error);
    if let ArtifactSinkError::Adapter(inner) = error {
        source = Some(inner.as_ref());
    }
    while let Some(inner) = source {
        told.push_str(&format!(" {inner} {inner:?}"));
        source = inner.source();
    }
    assert!(!told.contains(FAKE_TOKEN), "{told}");
}

async fn put(client: &HttpAgentApi) -> Result<ArtifactRef, ArtifactSinkError> {
    client.put("a.txt", "text/plain", b"content".to_vec()).await
}

/// A port on which nothing listens.
fn closed_port() -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("address")
}

async fn check_download_digest(dir: &Path) {
    for (label, etag, fits) in [
        ("right", Some(hex::encode(Sha256::digest(b"content"))), true),
        ("changed", Some("0".repeat(64)), false),
        ("missing", None, false),
    ] {
        let (server, count) = scripted(move |_| {
            let mut response = "content".into_response();
            if let Some(digest) = &etag {
                let value = format!("\"sha256-{digest}\"").parse();
                let headers = response.headers_mut();
                headers.insert(header::ETAG, value.expect("a header value"));
            }
            response
        })
        .await;
        let dest = dir.join(label);
        let result = client_of(&server.url(), &[])
            .download_input(&an_input(), &dest)
            .await;
        assert_eq!(calls(&count), 1, "{label}");
        if fits {
            result.expect("the digest fits");
            assert_eq!(std::fs::read(&dest).expect("the file"), b"content");
        } else {
            assert_adapter(result, label);
            assert!(!dest.exists(), "{label}");
        }
    }

    // An existing file is never written to.
    let existing = dir.join("existing");
    std::fs::write(&existing, "untouched").expect("a file");
    let digest = hex::encode(Sha256::digest(b"content"));
    let (server, _) = scripted(move |_| {
        let etag = format!("\"sha256-{digest}\"");
        ([(header::ETAG, etag)], "content").into_response()
    })
    .await;
    let result = client_of(&server.url(), &[])
        .download_input(&an_input(), &existing)
        .await;
    assert_adapter(result, "existing");
    assert_eq!(std::fs::read(&existing).expect("the file"), b"untouched");
}

async fn check_refused_uploads() {
    for (status, code) in [
        (StatusCode::UNPROCESSABLE_ENTITY, "checksum_mismatch"),
        (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
    ] {
        let (server, count) = scripted(move |_| error_code(status, code)).await;
        let result = put(&client_of(&server.url(), &[10, 10])).await;
        match result {
            Err(ArtifactSinkError::Invalid(told)) => assert_eq!(told, code),
            other => panic!("{code}: {other:?}"),
        }
        assert_eq!(calls(&count), 1, "{code}");
    }

    let (server, count) =
        scripted(|_| error_code(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")).await;
    assert_adapter(put(&client_of(&server.url(), &[10, 10])).await, "500");
    assert_eq!(calls(&count), 1, "a 500 is not repeated");
}

/// An upload that arrived but was never answered is not repeated.
async fn check_unanswered_upload() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let connections = Arc::new(Mutex::new(0));
    let seen = connections.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.expect("a connection");
            *seen.lock().expect("count lock") += 1;
            let mut sent = Vec::new();
            while !sent.ends_with(b"content") {
                if stream.read_buf(&mut sent).await.expect("read") == 0 {
                    break;
                }
            }
        }
    });
    assert_adapter(put(&client_of(&url, &[10, 10])).await, "unanswered");
    server.abort();
    assert_eq!(calls(&connections), 1);
}

async fn check_rate_limit() {
    let (server, count) = scripted(|call| {
        if call == 1 {
            let limited = error_code(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
            ([(header::RETRY_AFTER, "1")], limited).into_response()
        } else {
            stored()
        }
    })
    .await;
    let started = Instant::now();
    let result = put(&client_of(&server.url(), &[10])).await;
    assert_eq!(result.expect("the second call").name, "a.txt");
    assert_eq!(calls(&count), 2);
    let waited = started.elapsed();
    assert!(waited >= Duration::from_secs(1), "Retry-After: {waited:?}");
}

async fn check_closed_ports() {
    let started = Instant::now();
    let client = client_of(&format!("http://{}", closed_port()), &[10, 10]);
    assert_adapter(put(&client).await, "closed");
    assert!(started.elapsed() >= Duration::from_millis(20), "two delays");

    let address = closed_port();
    let client = client_of(&format!("http://{address}"), &[500, 500]);
    let late = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let listener = TcpListener::bind(address).await.expect("bind the port");
        Server::on(listener, Router::new().fallback(|| async { stored() }))
    };
    let (result, _server) = tokio::join!(put(&client), late);
    result.expect("the listener is reached");
}

const PROXIED: &str = "OLYMPUS_T4_PROXIED_API";

#[tokio::test]
async fn http_client_failures() {
    // The run of this test in a process with a proxy, started below.
    if let Ok(url) = std::env::var(PROXIED) {
        put(&client_of(&url, &[])).await.expect("no proxy is used");
        return;
    }

    let scratch = TempDir::new().expect("scratch directory");
    tokio::join!(
        check_download_digest(scratch.path()),
        check_refused_uploads(),
        check_unanswered_upload(),
        check_rate_limit(),
        check_closed_ports(),
    );

    let (server, count) = scripted(|_| stored()).await;
    let proxy = format!("http://{}", closed_port());
    let mut child = tokio::process::Command::new(std::env::current_exe().expect("this binary"));
    child
        .args(["--exact", "http_client_failures"])
        .env(PROXIED, server.url())
        .env_remove("NO_PROXY")
        .env_remove("no_proxy");
    for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        child.env(name, &proxy);
    }
    let output = child.output().await.expect("run this test again");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(calls(&count), 1, "the API was reached directly");
}
