//! The world of the approval API tests: two governed projects, one router and a manual clock.

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use base64::Engine;
use chrono::{DateTime, Duration, SubsecRound, Utc};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
    owner_channel::token::mint_owner_channel_token,
    release::EvidenceKind,
};
use olympus_testkit::{
    ManualClock, TestDb, new_id,
    release::{
        DEPLOY_REPOSITORY, DEPLOY_WORKFLOW, advance_to_approval, candidate_subject,
        record_producer_evidence, release_digest, release_project, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use super::keys::{FAKE_RSA_MODULUS, FAKE_RSA_PRIVATE_KEY};

pub const OWNER: &str = "owner-session-token";
pub const OBSERVER: &str = "observer-session-token";
pub const ORIGIN: &str = "https://olympus.example.com";
pub const CSRF: &str = "csrf-fixture";
const PRODUCER_REPOSITORY: &str = "HeliosPersonal/constant-learning";
const PRODUCER_WORKFLOW: &str =
    "HeliosPersonal/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";
pub const OTHER_DEPLOY_REPOSITORY: &str = "HeliosPersonal/other-helios";
pub const OTHER_DEPLOY_WORKFLOW: &str =
    "HeliosPersonal/other-helios/.github/workflows/olympus-deploy.yml@refs/heads/main";
const CHANNEL_KEY: [u8; 32] = [7; 32];

#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    /// The run started; `approval` is pending.
    Started,
    /// `approval` waits; the run has no candidate.
    Waiting,
    /// `approval` waits and the run has a qualified candidate.
    Qualified,
}

pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub router: Router,
    pub issuer: String,
    pub project: ProjectId,
    pub run: RunId,
    pub other: ProjectId,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.server.abort();
    }
}

pub fn digest() -> String {
    release_digest('1')
}

fn pin(repository: &str, workflow: &str, environment: Option<&str>, project: ProjectId) -> Value {
    json!({"repository":repository,"git_ref":"refs/heads/main","workflow":workflow,
        "environment":environment,"project_id":project.to_string()})
}

pub async fn world_at(stage: Stage) -> World {
    let db = TestDb::fresh().await;
    // Tokens carry wall-clock times, so the manual clock starts at the present second.
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    let other = release_project(&db, &clock, "other-project").await;
    seed_release_target(&db, other).await;
    sqlx::query("UPDATE olympus.release_target SET deploy_repository = $2 WHERE project_id = $1")
        .bind(other.as_uuid())
        .bind(OTHER_DEPLOY_REPOSITORY)
        .execute(&db.admin)
        .await
        .expect("other deploy repository");
    let run = start_release_run(&db, &clock, project, "REL-1").await;
    if stage != Stage::Started {
        advance_to_approval(&db, &clock, run).await;
    }
    if stage != Stage::Waiting {
        seed_qualified_candidate(&db.app, &db.admin, clock.clone(), project, run, &digest()).await;
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake issuer");
    let issuer = format!("http://{}", listener.local_addr().expect("address"));
    let jwks = json!({"keys":[{"kty":"RSA","kid":"fixture-key","use":"sig","alg":"RS256","n":FAKE_RSA_MODULUS,"e":"AQAB"}]});
    let fake = Router::new().route(
        "/jwks",
        axum::routing::get(move || {
            let jwks = jwks.clone();
            async move { axum::Json(jwks) }
        }),
    );
    let server =
        tokio::spawn(async move { axum::serve(listener, fake).await.expect("fake server") });
    let pins = json!([
        pin(DEPLOY_REPOSITORY, DEPLOY_WORKFLOW, None, project),
        pin(
            PRODUCER_REPOSITORY,
            PRODUCER_WORKFLOW,
            Some("candidate"),
            project
        ),
        pin(OTHER_DEPLOY_REPOSITORY, OTHER_DEPLOY_WORKFLOW, None, other),
    ])
    .to_string();
    let channel_key = base64::engine::general_purpose::STANDARD.encode(CHANNEL_KEY);
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some(ORIGIN.into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_GITHUB_OIDC_ISSUER" => Some(issuer.clone()),
        "OLYMPUS_GITHUB_OIDC_AUDIENCE" => Some("olympus".into()),
        "OLYMPUS_GITHUB_OIDC_JWKS_URL" => Some(format!("{issuer}/jwks")),
        "OLYMPUS_GITHUB_PINS" => Some(pins.clone()),
        "OLYMPUS_OWNER_CHANNEL_KEY" => Some(channel_key.clone()),
        _ => None,
    })
    .expect("configuration");
    let router = build_router_with_auth(AppState::new(db.app.clone(), clock.clone()), config);
    let world = World {
        db,
        clock,
        router,
        issuer,
        project,
        run,
        other,
        server,
    };
    world.member("owner", OWNER, None).await;
    world
}

/// A waiting approval with a qualified candidate and an owner session.
pub async fn world() -> World {
    world_at(Stage::Qualified).await
}

pub fn code(value: &Value) -> &str {
    value["error"]["code"].as_str().unwrap_or("")
}

#[track_caller]
pub fn assert_refused(answer: (StatusCode, Value), status: StatusCode, expected: &str) {
    assert_eq!(
        (answer.0, code(&answer.1)),
        (status, expected),
        "{}",
        answer.1
    );
}

pub fn with(value: &Value, key: &str, replacement: impl Into<Value>) -> Value {
    let mut value = value.clone();
    value[key] = replacement.into();
    value
}

impl World {
    pub fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    pub async fn send(&self, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            self.router.clone().oneshot(request),
        )
        .await
        .expect("the router answers in time")
        .expect("router must respond");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, value)
    }

    /// A member with a session authenticated at the present instant of the clock.
    pub async fn member(&self, role: &str, token: &str, grant: Option<ProjectId>) {
        let member = new_id();
        sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::olympus.member_role)")
            .bind(member).bind(member.to_string()).bind(role).execute(&self.db.app).await.expect("member");
        sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, $4, $5, $6)")
            .bind(new_id()).bind(token.as_bytes()).bind(member).bind(CSRF)
            .bind(self.now()).bind(self.now() + Duration::days(1))
            .execute(&self.db.app).await.expect("session");
        if let Some(project) = grant {
            sqlx::query(
                "INSERT INTO olympus.project_grant (member_id, project_id) VALUES ($1, $2)",
            )
            .bind(member)
            .bind(project.as_uuid())
            .execute(&self.db.app)
            .await
            .expect("grant");
        }
    }

    pub async fn get(&self, uri: &str, session: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri(uri)
            .header("host", "olympus.example.com")
            .header("cookie", format!("olympus_session={session}"))
            .body(Body::empty())
            .expect("request");
        let (status, _, value) = self.send(request).await;
        (status, value)
    }

    /// A Human POST with the given Origin and CSRF token.
    pub async fn post_human(
        &self,
        uri: &str,
        session: &str,
        origin: &str,
        csrf: Option<&str>,
        body: &Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("host", "olympus.example.com")
            .header("cookie", format!("olympus_session={session}"))
            .header("origin", origin)
            .header("content-type", "application/json");
        if let Some(csrf) = csrf {
            request = request.header("x-csrf-token", csrf);
        }
        let (status, _, value) = self
            .send(request.body(Body::from(body.to_string())).expect("request"))
            .await;
        (status, value)
    }

    pub fn decision_uri(&self, project: ProjectId) -> String {
        format!(
            "/api/v1/projects/{project}/runs/{}/steps/approval/decision",
            self.run
        )
    }

    pub async fn decide(&self, session: &str, subject: &Value) -> (StatusCode, Value) {
        let body = json!({"decision":"approved","subject":subject,"comment":""});
        self.post_human(
            &self.decision_uri(self.project),
            session,
            ORIGIN,
            Some(CSRF),
            &body,
        )
        .await
    }

    pub async fn subject(&self) -> Value {
        candidate_subject(&self.db.app, self.clock.clone(), self.project, self.run).await
    }

    /// The owner approves the current candidate; returns the approval id and the subject.
    pub async fn approve(&self) -> (Uuid, Value) {
        let subject = self.subject().await;
        let (status, value) = self.decide(OWNER, &subject).await;
        assert_eq!(
            (status, value["status"].as_str()),
            (StatusCode::OK, Some("recorded")),
            "{value}"
        );
        let id = sqlx::query_scalar(
            "SELECT approval_id FROM olympus.release_approval WHERE run_id = $1",
        )
        .bind(self.run.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("one release approval");
        (id, subject)
    }

    pub fn view_uri(&self, project: ProjectId, node: &str) -> String {
        format!(
            "/api/v1/projects/{project}/runs/{}/approval/{node}",
            self.run
        )
    }

    pub async fn view(&self, session: &str) -> Value {
        let (status, value) = self
            .get(&self.view_uri(self.project, "approval"), session)
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
        value["approval"].clone()
    }

    pub async fn revoke(&self, session: &str, reason: &str) -> (StatusCode, Value) {
        let uri = format!("{}/revoke", self.view_uri(self.project, "approval"));
        self.post_human(&uri, session, ORIGIN, Some(CSRF), &json!({"reason":reason}))
            .await
    }

    fn sign(&self, repository: &str, workflow: &str, environment: Option<&str>) -> String {
        self.sign_run(repository, workflow, environment, "42", 1)
    }

    fn sign_run(
        &self,
        repository: &str,
        workflow: &str,
        environment: Option<&str>,
        run_id: &str,
        attempt: i64,
    ) -> String {
        let now = Utc::now().timestamp();
        let mut claims = json!({"iss":self.issuer,"aud":"olympus","exp":now+300,"iat":now,
            "sub":"job","repository":repository,"ref":"refs/heads/main",
            "job_workflow_ref":workflow,"run_id":run_id,"run_attempt":attempt.to_string()});
        if let Some(environment) = environment {
            claims["environment"] = json!(environment);
        }
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("fixture-key".into());
        let key = EncodingKey::from_rsa_pem(FAKE_RSA_PRIVATE_KEY.as_bytes()).expect("fake key");
        encode(&header, &claims, &key).expect("signed token")
    }

    pub fn deploy_token(&self) -> String {
        self.sign(DEPLOY_REPOSITORY, DEPLOY_WORKFLOW, None)
    }

    /// The deploy token of the workflow run that the body names.
    pub fn deploy_token_for(&self, body: &Value) -> String {
        self.token_of_run(DEPLOY_REPOSITORY, DEPLOY_WORKFLOW, None, body)
    }

    pub fn other_deploy_token_for(&self, body: &Value) -> String {
        self.token_of_run(OTHER_DEPLOY_REPOSITORY, OTHER_DEPLOY_WORKFLOW, None, body)
    }

    pub fn producer_token_for(&self, body: &Value) -> String {
        self.token_of_run(
            PRODUCER_REPOSITORY,
            PRODUCER_WORKFLOW,
            Some("candidate"),
            body,
        )
    }

    fn token_of_run(
        &self,
        repository: &str,
        workflow: &str,
        environment: Option<&str>,
        body: &Value,
    ) -> String {
        let run_id = body["workflow_run_id"].as_str().expect("run id");
        let attempt = body["workflow_run_attempt"].as_i64().expect("attempt");
        self.sign_run(repository, workflow, environment, run_id, attempt)
    }

    pub fn channel_token(&self) -> String {
        mint_owner_channel_token(&CHANNEL_KEY, self.now() + Duration::seconds(60))
    }

    /// A POST with a bearer token.
    pub async fn post_bearer(
        &self,
        uri: &str,
        token: &str,
        body: Vec<u8>,
    ) -> (StatusCode, HeaderMap, Value) {
        let request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("host", "olympus.example.com")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body))
            .expect("request");
        self.send(request).await
    }

    pub async fn claim_as(&self, token: &str, body: &Value) -> (StatusCode, Value) {
        let (status, _, value) = self
            .post_bearer(
                "/api/v1/machine/release/claim",
                token,
                body.to_string().into_bytes(),
            )
            .await;
        (status, value)
    }

    pub async fn claim(&self, body: &Value) -> (StatusCode, Value) {
        self.claim_as(&self.deploy_token_for(body), body).await
    }

    pub async fn report_as(&self, token: &str, body: &Value) -> (StatusCode, Value) {
        let (status, _, value) = self
            .post_bearer(
                "/api/v1/machine/release/report",
                token,
                body.to_string().into_bytes(),
            )
            .await;
        (status, value)
    }

    pub async fn report(&self, body: &Value) -> (StatusCode, Value) {
        self.report_as(&self.deploy_token_for(body), body).await
    }

    pub fn operation_key(&self) -> String {
        format!("{}:deploy:0", self.run)
    }

    /// New passing test evidence of the same build, which changes the verification revision.
    pub async fn new_evidence(&self) {
        record_producer_evidence(
            &self.db.app,
            self.clock.clone(),
            self.project,
            self.run,
            EvidenceKind::Tests,
            &digest(),
            2,
        )
        .await;
    }

    /// A newer candidate of another run, which supersedes the candidate of this world.
    pub async fn supersede(&self) {
        let run = start_release_run(&self.db, &self.clock, self.project, "REL-2").await;
        record_producer_evidence(
            &self.db.app,
            self.clock.clone(),
            self.project,
            run,
            EvidenceKind::Build,
            &release_digest('2'),
            1,
        )
        .await;
    }

    pub async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count")
    }

    pub async fn base_digest(&self) -> Option<String> {
        sqlx::query_scalar("SELECT base_digest FROM olympus.release_target WHERE project_id = $1")
            .bind(self.project.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("base digest")
    }

    pub async fn operation(&self) -> (String, Option<Value>) {
        sqlx::query_as(
            "SELECT state::text, result FROM olympus.operation WHERE run_id = $1 AND kind = 'deploy'",
        )
        .bind(self.run.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("one deploy operation")
    }

    pub async fn history(&self, name: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM olympus.execution_history WHERE run_id = $1 AND event_name = $2",
        )
        .bind(self.run.as_uuid())
        .bind(name)
        .fetch_one(&self.db.admin)
        .await
        .expect("history")
    }

    pub async fn claim_rejections(&self) -> Vec<Value> {
        sqlx::query_scalar("SELECT payload FROM olympus.audit_event WHERE event_name = 'release.claim.rejected' ORDER BY seq")
            .fetch_all(&self.db.admin)
            .await
            .expect("audit")
    }

    /// The decision wrote no signal, approval, release record or deploy operation.
    pub async fn assert_nothing_approved(&self) {
        for table in ["signal", "approval", "release_approval"] {
            assert_eq!(self.count(table).await, 0, "{table}");
        }
        let operations: i64 =
            sqlx::query_scalar("SELECT count(*) FROM olympus.operation WHERE kind = 'deploy'")
                .fetch_one(&self.db.admin)
                .await
                .expect("count");
        assert_eq!(operations, 0);
    }
}

pub fn claim_body(approval: Uuid, subject: &Value, run_id: &str, attempt: i32) -> Value {
    json!({"schema_version":1,"approval_id":approval,"target":subject["target"],
        "image_digest":subject["image_digest"],"source_sha":subject["source_sha"],
        "live_digest":null,"workflow_run_id":run_id,"workflow_run_attempt":attempt})
}

pub fn report_body(
    operation_key: &str,
    run_id: &str,
    digest: &str,
    rolled_out: DateTime<Utc>,
) -> Value {
    json!({"schema_version":1,"operation_key":operation_key,"workflow_run_id":run_id,
        "workflow_run_attempt":1,"outcome":"succeeded","observed_generation":7,
        "observed_digest":digest,"rollout_completed_at":rolled_out,"health":"healthy","reason":null})
}
