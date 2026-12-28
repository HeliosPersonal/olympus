//! Listener boundaries for agent Jobs (T21).
#![allow(clippy::disallowed_methods)]

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_api::{
    app::{AppState, build_agent_router, build_router_with_auth, build_split_main_router},
    auth::config::AuthConfig,
};
use olympus_app::{
    artifacts::{NewArtifact, store::PutLimits},
    execution::{Claim, WorkQueue},
};
use olympus_domain::{
    agent_token::mint_agent_token, clock::Clock, domain::actor::Actor, ids::ArtifactId,
    storage::claims::ClaimConfig, workflow::step_result::ArtifactRef,
};
use olympus_postgres::PgExecution;
use olympus_testkit::{
    ManualClock, PvcStore, TestDb, artifact_service::upload, fixtures::insert_ready_steps, new_id,
};
use sha2::{Digest, Sha256};
use std::{net::SocketAddr, sync::Arc};
use tempfile::TempDir;
use tower::ServiceExt;
use uuid::Uuid;

const KEY: [u8; 32] = [42; 32];
const HOST: &str = "olympus.example.com";

fn start() -> DateTime<Utc> {
    "2026-12-14T10:00:00Z".parse().expect("test instant")
}

/// Two projects with one claimed step each and a sealed artifact store.
struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    store: Arc<PvcStore>,
    claim: Claim,
    _other: Claim,
    _scratch: TempDir,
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
            _other: other,
            _scratch: scratch,
        }
    }

    /// The agent router for requests to `host`.
    fn config(&self, host: &str) -> AuthConfig {
        AuthConfig::from_lookup(|name| match name {
            "OLYMPUS_ENV" => Some("development".to_owned()),
            "OLYMPUS_ALLOWED_HOSTS" => Some(host.to_owned()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
            "OLYMPUS_AGENT_TOKEN_KEY" => Some(STANDARD.encode(KEY)),
            "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.0/8".to_owned()),
            _ => None,
        })
        .expect("a valid configuration")
    }

    fn production_config(&self) -> AuthConfig {
        AuthConfig::from_lookup(|name| match name {
            "OLYMPUS_ENV" => Some("production".into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some(HOST.into()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
            "OLYMPUS_AGENT_TOKEN_KEY" => Some(STANDARD.encode(KEY)),
            "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION" => {
                Some("authenticated-source-and-protected-headers".into())
            }
            "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.1/32".into()),
            "OLYMPUS_OIDC_CLIENT_ID" => Some("olympus".into()),
            "OLYMPUS_OIDC_CLIENT_SECRET" => Some("fake-secret".into()),
            "OLYMPUS_CF_ACCESS_AUD" => Some("fake-audience".into()),
            "OLYMPUS_OIDC_ISSUER"
            | "OLYMPUS_OIDC_AUTHORIZE_URL"
            | "OLYMPUS_OIDC_TOKEN_URL"
            | "OLYMPUS_OIDC_JWKS_URL"
            | "OLYMPUS_CF_ACCESS_ISSUER"
            | "OLYMPUS_CF_ACCESS_JWKS_URL" => Some("https://identity.example/test".into()),
            _ => None,
        })
        .expect("production fixture configuration")
    }

    async fn owner_session(&self) {
        let member = new_id();
        sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', 'owner', 'owner', 'owner'::member_role)")
            .bind(member).execute(&self.db.app).await.expect("owner");
        sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, $2, $3, 'csrf-fixture', $4, $5)")
            .bind(new_id()).bind(Sha256::digest(b"owner-session-token").to_vec())
            .bind(member).bind(start()).bind(start() + TimeDelta::hours(1))
            .execute(&self.db.app).await.expect("session");
    }

    fn state(&self) -> AppState {
        AppState::new(self.db.app.clone(), self.clock.clone())
            .with_artifacts(self.store.clone(), 16 << 20)
    }

    fn router(&self) -> Router {
        build_agent_router(self.state(), self.config(HOST))
    }

    fn main_router(&self) -> Router {
        build_router_with_auth(self.state(), self.config(HOST))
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
}

async fn send(
    router: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    cookie: bool,
    peer: &str,
    forwarded: &str,
) -> StatusCode {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", HOST)
        .header("cf-connecting-ip", forwarded)
        .header("x-olympus-run-id", "0190a000-0000-7000-8000-000000000003")
        .header("x-olympus-artifact-name", "test.txt");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if cookie {
        request = request.header("cookie", "olympus_session=test");
    }
    let mut request = request.body(Body::from("test")).expect("request");
    request.extensions_mut().insert(ConnectInfo(
        peer.parse::<SocketAddr>()
            .expect("test operation must succeed"),
    ));
    let response = router.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let _ = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    status
}

fn heartbeat(claim: &Claim) -> String {
    format!("/api/v1/agent/attempts/{}/heartbeat", claim.attempt_id)
}
fn input(claim: &Claim, artifact: ArtifactId) -> String {
    format!(
        "/api/v1/agent/attempts/{}/inputs/{artifact}",
        claim.attempt_id
    )
}
fn upload_path(claim: &Claim) -> String {
    format!("/api/v1/projects/{}/artifacts", claim.project_id)
}

fn agent_upload(claim: &Claim, token: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(upload_path(claim))
        .header("host", HOST)
        .header("authorization", format!("Bearer {token}"))
        .header("x-olympus-run-id", claim.run_id.to_string())
        .header("x-olympus-step-id", claim.step_id.to_string())
        .header("x-olympus-attempt-id", claim.attempt_id.to_string())
        .header("x-olympus-artifact-name", "output.txt")
        .body(Body::from("output"))
        .expect("upload request")
}

#[tokio::test]
async fn agent_listener_serves_heartbeat_inputs_and_upload() {
    let world = World::new().await;
    let claim = &world.claim;
    let artifact = world.seal(claim, "input.txt", b"input").await;
    world.declare(claim, &[artifact.artifact_id]).await;
    let router = build_agent_router(world.state(), world.production_config());
    let token = world.token(claim);
    let peer = "127.0.0.1:1234";
    let forwarded = "192.0.2.1";
    assert_eq!(
        send(&router, "GET", "/healthz", None, false, peer, forwarded).await,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &router,
            "POST",
            &heartbeat(claim),
            Some(&token),
            false,
            peer,
            forwarded
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &router,
            "GET",
            &input(claim, artifact.artifact_id),
            Some(&token),
            false,
            peer,
            forwarded
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        router
            .oneshot(agent_upload(claim, &token))
            .await
            .expect("response")
            .status(),
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn agent_listener_serves_nothing_else() {
    let world = World::new().await;
    let router = world.router();
    let peer = "127.0.0.1:1234";
    for (method, path) in [
        ("POST", "/api/v1/webhooks/github".to_owned()),
        ("POST", "/api/v1/machine/ci-results".to_owned()),
        ("GET", "/api/v1/auth/session".to_owned()),
        ("GET", "/api/v1/projects".to_owned()),
        ("GET", format!("{}/{}", upload_path(&world.claim), new_id())),
        ("GET", "/".to_owned()),
        ("GET", "/readyz".to_owned()),
        ("GET", "/api/v1/agent/unknown".to_owned()),
    ] {
        assert_eq!(
            send(&router, method, &path, None, false, peer, "192.0.2.1").await,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    for (token, cookie) in [
        (None, false),
        (None, true),
        (Some("other"), false),
        (Some("v1.invalid"), false),
    ] {
        assert_eq!(
            send(
                &router,
                "POST",
                &upload_path(&world.claim),
                token,
                cookie,
                peer,
                "192.0.2.1"
            )
            .await,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn agent_listener_ignores_forwarded_headers() {
    let world = World::new().await;
    let router = world.router();
    let path = "/api/v1/agent/attempts/invalid/heartbeat";
    let first = send(
        &router,
        "POST",
        path,
        None,
        false,
        "127.0.0.1:1234",
        "192.0.2.1",
    )
    .await;
    assert_ne!(first, StatusCode::TOO_MANY_REQUESTS);
    let mut limited = false;
    for index in 0..110 {
        let forwarded = format!("192.0.2.{}", index + 1);
        let status = send(
            &router,
            "POST",
            path,
            None,
            false,
            "127.0.0.1:1234",
            &forwarded,
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(
        limited,
        "changing forwarded addresses must share the TCP peer limit"
    );
    assert_eq!(
        send(
            &router,
            "POST",
            path,
            None,
            false,
            "127.0.0.2:1234",
            "192.0.2.1"
        )
        .await,
        first,
        "a different TCP peer has its own limit"
    );
}

#[tokio::test]
async fn unset_agent_bind_keeps_agent_routes_on_the_main_listener() {
    let world = World::new().await;
    let router = world.main_router();
    let claim = &world.claim;
    let token = world.token(claim);
    let artifact = world.seal(claim, "input.txt", b"input").await;
    world.declare(claim, &[artifact.artifact_id]).await;
    let peer = "127.0.0.1:1234";
    assert_eq!(
        send(
            &router,
            "POST",
            &heartbeat(claim),
            Some(&token),
            false,
            peer,
            "192.0.2.1"
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        send(
            &router,
            "GET",
            &input(claim, artifact.artifact_id),
            Some(&token),
            false,
            peer,
            "192.0.2.1"
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        router
            .oneshot(agent_upload(claim, &token))
            .await
            .expect("response")
            .status(),
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn production_main_boundary_precedes_authentication() {
    let world = World::new().await;
    let router = build_split_main_router(world.state(), world.production_config());
    for path in [
        "/api/v1/agent/attempts/x/heartbeat",
        "/api/v1/agent/attempts/x/inputs/y",
        "/api/v1/agent/unknown",
    ] {
        for token in [None, Some("v1.invalid")] {
            assert_eq!(
                send(
                    &router,
                    "POST",
                    path,
                    token,
                    false,
                    "127.0.0.1:1234",
                    "192.0.2.1"
                )
                .await,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }
    assert_eq!(
        send(
            &router,
            "POST",
            &upload_path(&world.claim),
            Some(&world.token(&world.claim)),
            false,
            "127.0.0.1:1234",
            "192.0.2.1"
        )
        .await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn split_main_listener_accepts_eligible_human_upload() {
    let world = World::new().await;
    world.owner_session().await;
    let router = build_split_main_router(world.state(), world.config(HOST));
    let request = Request::builder()
        .method("POST")
        .uri(upload_path(&world.claim))
        .header("host", HOST)
        .header("cookie", "olympus_session=owner-session-token")
        .header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture")
        .header("x-olympus-run-id", world.claim.run_id.to_string())
        .header("x-olympus-artifact-name", "human.txt")
        .body(Body::from("human upload"))
        .expect("upload request");
    assert_eq!(
        router.oneshot(request).await.expect("response").status(),
        StatusCode::CREATED
    );
}

#[cfg(unix)]
mod process {
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    use serde_json::Value;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{SocketAddr, TcpStream},
        process::{Child, Command, Stdio},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    const TIMEOUT: Duration = Duration::from_secs(5);

    struct Server {
        child: Child,
        _root: tempfile::TempDir,
    }
    impl Drop for Server {
        fn drop(&mut self) {
            if matches!(self.child.try_wait(), Ok(None)) {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }
    fn spawn(agent: &str) -> Server {
        let root = tempfile::TempDir::new().expect("test operation must succeed");
        let child = Command::new(env!("CARGO_BIN_EXE_olympus-api"))
            .env("OLYMPUS_API_BIND", "127.0.0.1:0")
            .env("OLYMPUS_AGENT_API_BIND", agent)
            .env("OLYMPUS_ENV", "development")
            .env("OLYMPUS_ALLOWED_HOSTS", "localhost")
            .env("OLYMPUS_ARTIFACT_ROOT", root.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("test operation must succeed");
        Server { child, _root: root }
    }
    fn started(child: &mut Child) -> Value {
        let stdout = child.stdout.take().expect("test operation must succeed");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            for line in reader.by_ref().lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line)
                    && value["event"] == "started"
                {
                    let _ = tx.send(value);
                    break;
                }
            }
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        });
        rx.recv_timeout(TIMEOUT).expect("started line")
    }
    fn request(addr: SocketAddr, method: &str, path: &str, authorization: &str) -> u16 {
        let mut stream = TcpStream::connect(addr).expect("test operation must succeed");
        stream
            .set_read_timeout(Some(TIMEOUT))
            .expect("test operation must succeed");
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: {authorization}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").expect("test operation must succeed");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("test operation must succeed");
        response
            .split_whitespace()
            .nth(1)
            .expect("test operation must succeed")
            .parse()
            .expect("test operation must succeed")
    }
    fn wait(child: &mut Child) -> std::process::ExitStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = child.try_wait().expect("test operation must succeed") {
                return status;
            }
            assert!(Instant::now() < deadline, "process did not exit");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn process_opens_the_agent_listener() {
        let mut server = spawn("127.0.0.1:0");
        let line = started(&mut server.child);
        let main: SocketAddr = line["addr"]
            .as_str()
            .expect("test operation must succeed")
            .parse()
            .expect("test operation must succeed");
        let agent: SocketAddr = line["agent_addr"]
            .as_str()
            .expect("test operation must succeed")
            .parse()
            .expect("test operation must succeed");
        assert_ne!(main, agent);
        assert_ne!(agent.port(), 0);
        assert_eq!(request(main, "GET", "/healthz", ""), 200);
        assert_eq!(request(agent, "GET", "/healthz", ""), 200);
        assert_eq!(request(agent, "GET", "/api/v1/projects", ""), 404);
        kill(Pid::from_raw(server.child.id() as i32), Signal::SIGTERM)
            .expect("test operation must succeed");
        assert!(wait(&mut server.child).success());
        assert!(TcpStream::connect(main).is_err());
        assert!(TcpStream::connect(agent).is_err());
    }

    #[test]
    fn main_listener_refuses_agent_routes_when_split() {
        let mut server = spawn("127.0.0.1:0");
        let line = started(&mut server.child);
        let main: SocketAddr = line["addr"]
            .as_str()
            .expect("test operation must succeed")
            .parse()
            .expect("test operation must succeed");
        for path in [
            "/api/v1/agent/attempts/x/heartbeat",
            "/api/v1/agent/attempts/x/inputs/y",
            "/api/v1/agent/unknown",
        ] {
            assert_eq!(
                request(main, "POST", path, "Bearer v1.invalid"),
                404,
                "{path}"
            );
        }
        assert_eq!(
            request(
                main,
                "POST",
                "/api/v1/projects/0190a000-0000-7000-8000-000000000002/artifacts",
                "Bearer v1.invalid"
            ),
            401
        );
        kill(Pid::from_raw(server.child.id() as i32), Signal::SIGTERM)
            .expect("test operation must succeed");
        assert!(wait(&mut server.child).success());
    }

    #[test]
    fn invalid_agent_bind_stops_the_start() {
        let mut server = spawn("not-an-address");
        let status = wait(&mut server.child);
        assert_eq!(status.code(), Some(78));
        let mut output = String::new();
        server
            .child
            .stderr
            .take()
            .expect("test operation must succeed")
            .read_to_string(&mut output)
            .expect("test operation must succeed");
        server
            .child
            .stdout
            .take()
            .expect("test operation must succeed")
            .read_to_string(&mut output)
            .expect("test operation must succeed");
        assert!(
            output.contains("OLYMPUS_AGENT_API_BIND") && output.contains("invalid_config"),
            "{output}"
        );
    }
}
