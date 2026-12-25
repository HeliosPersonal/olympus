//! constant-learning-poc T4, AC-04: the machine route, the read routes and the admin command.

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

use std::{process::Command, sync::Arc};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use chrono::{DateTime, Utc};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::release::{PairEvidence, ReleaseEvidence};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
};
use olympus_postgres::release::PgReleaseEvidence;
use olympus_testkit::{
    ManualClock, TestDb,
    fixtures::insert_ready_steps,
    new_id,
    release::{seed_passed_verdict, seed_release_target},
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const TARGET: &str = "constant-learning-production";
const REPOSITORY: &str = "HeliosPersonal/constant-learning";
const WORKFLOW: &str =
    "HeliosPersonal/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";
const OTHER_WORKFLOW: &str =
    "HeliosPersonal/constant-learning/.github/workflows/other.yml@refs/heads/main";
const OTHER_REPOSITORY: &str = "HeliosPersonal/other";
const ROUTE: &str = "/api/v1/machine/release-evidence";
const OWNER_TOKEN: &str = "owner-session-token";
const OBSERVER_TOKEN: &str = "observer-session-token";

const FAKE_RSA_PRIVATE_KEY: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQC2XYeuF8RxbyRn
m0U0IeV8yXmiMKBd93Vy0F3cX3d76KXyAmCn9+ugvscFvmUCgfCw5+gvEiAO1Ah9
IjZfoyOyAe3VL1tAwOKrXzSNlcEBghma0WFMIKsiEkvMGCAyN84LEjigTV8QIv2y
7KnlxR81+/X1Ktctg1sT1ITuawcs6XzOxHh14O+djy2XiyiUYyAh+F1v/tHP+9oc
7Bz2ifYAepeEqlDr5PF7jdooKQVKuwx0YZjXDfcKeLuq7NMmrj1P1e4/ih3sSAhX
vmVn8WOhPxGh68VJ34LamaiJ69Xie9LHPyUR2TAqFEp1P8ezC/5Wx3RE7y7BzMd3
/rM8YhgpAgMBAAECggEALZihDfQ/V6VUUttNqEU5XcP6N4U084mlwfk7Hph4BXEb
3LCffh/MuDo7BMKf+sqGZZT2Rp6fiVWWccMWGT9u81jsIDtg84XGptZ9C1GAGmJv
CHiFfUVFxJUSgosdsbCmQbpikiIGPMCi8hOePybUMOk4i/4UIvsO0Jx4SCxWdPHX
ltoblwCGwiT2qcEE5NUmPT1wMeAjoQayaxqnZQluJ9Z/FeiOVZnd4OsSIVARvMbq
VlM09yg5AaFCCkN7FN6LnOaqGrtHjCHsI5tuVxixBAFD6JOvhqOylLxH1Wnu+3Ba
5HyzB9pRiWRlDeku3miQMnlg0mJgkixchBC4szYJAQKBgQDslO2a9YE+RJg/J/dz
itZ9dIMnMkBkc1iQtZhcK8CO+1jN0vIJu9txXwezmyXiU7lbmKkEabp+S2eRJwz9
QEQJToyxrvaQRkIISxmkwDazdzTgLkUQwcPdq6H0cvbnVcdB0G8s4TbLUPazZHVp
FlGZY1I0BHzDm8vrHAFk7uE7uQKBgQDFVWc3OSF0QDDRZZ1KJXuW7ESKBd7WVLI7
KJFs3qV7X2xbq4nnqmTfVmiLSFR8ONUFzBrkMWCXrrCe2icOS0CLYMUkq70rO3Nz
iuqGr25SGjGQkU9m2Tw3SKt0Mi0DNpHouLOLAdZ1qb9YOYglkCUPMfz+03EHXuta
RlkIX/VX8QKBgHldXRblYsvivIeJpTOswaPSJYXyDX56fbCet+5ws3OmFURhNrEv
ob9jFLxalvCoKqqGgg41fupTHGomMk+orD5qAVsVen9Ay5cdj6YoxOcD/CgVFHEo
NaZ96bNRVsAODQ4CM0Y+srFSc3xLyL+EJ5Acl4r/0lE2l0GhOEXjFcBhAoGAXzDJ
b4wxpSBp7Dj2XRQjwDQNA/+89Os6Zus0662jahYn8TiYd5ZsvoeyOq4TgzDvIbLJ
rhZboA/2x0o42N5YLmPp9byarkYpdS0n4PyzXQuhqTlPci+MqqZ1fsHNkOU8EWU3
xvCGAZB26xoloOkd12ynvE1HEuUo5w1UWYPgmCECgYBqBJDeorn19sKQOaWBD974
LUv+6oIwxjKlqLl/shdBOWw9452wkP7OJozFe2FlVy+ZiOmCGoxT7aU6C9J92yH0
OzkCQYlMAUPx++a3TilUSPlzkKaPm064tWKojyDngnJ+41S46ZPWbFJJKrwmuzfy
+Ro1b2jGN/haHW4ZA7DPKQ==
-----END PRIVATE KEY-----
"#;
const FAKE_RSA_MODULUS: &str = "tl2HrhfEcW8kZ5tFNCHlfMl5ojCgXfd1ctBd3F93e-il8gJgp_froL7HBb5lAoHwsOfoLxIgDtQIfSI2X6MjsgHt1S9bQMDiq180jZXBAYIZmtFhTCCrIhJLzBggMjfOCxI4oE1fECL9suyp5cUfNfv19SrXLYNbE9SE7msHLOl8zsR4deDvnY8tl4solGMgIfhdb_7Rz_vaHOwc9on2AHqXhKpQ6-Txe43aKCkFSrsMdGGY1w33Cni7quzTJq49T9XuP4od7EgIV75lZ_FjoT8RoevFSd-C2pmoievV4nvSxz8lEdkwKhRKdT_Hswv-Vsd0RO8uwczHd_6zPGIYKQ";

/// The instant of the API clock, five minutes after the fixtures were observed.
fn now() -> DateTime<Utc> {
    "2026-12-25T10:05:00Z".parse().expect("timestamp")
}

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

struct World {
    db: TestDb,
    router: Router,
    clock: Arc<ManualClock>,
    issuer: String,
    project: ProjectId,
    run: RunId,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn project_and_run(db: &TestDb) -> (ProjectId, RunId) {
    let step = insert_ready_steps(db, 1, now()).await[0];
    let (project, run): (Uuid, Uuid) =
        sqlx::query_as("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
            .bind(step.as_uuid())
            .fetch_one(&db.admin)
            .await
            .expect("fixture step");
    (ProjectId(project), RunId(run))
}

fn pin(repository: &str, workflow: &str, environment: Option<&str>, project: ProjectId) -> Value {
    json!({"repository":repository,"git_ref":"refs/heads/main","workflow":workflow,
        "environment":environment,"project_id":project.to_string()})
}

async fn world_with(pins: impl FnOnce(ProjectId) -> Vec<Value>) -> World {
    let db = TestDb::fresh().await;
    let (project, run) = project_and_run(&db).await;
    seed_release_target(&db, project).await;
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
    let pins = Value::Array(pins(project)).to_string();
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_GITHUB_OIDC_ISSUER" => Some(issuer.clone()),
        "OLYMPUS_GITHUB_OIDC_AUDIENCE" => Some("olympus".into()),
        "OLYMPUS_GITHUB_OIDC_JWKS_URL" => Some(format!("{issuer}/jwks")),
        "OLYMPUS_GITHUB_PINS" => Some(pins.clone()),
        _ => None,
    })
    .expect("configuration");
    let clock = Arc::new(ManualClock::new(now()));
    let router = build_router_with_auth(AppState::new(db.app.clone(), clock.clone()), config);
    World {
        db,
        router,
        clock,
        issuer,
        project,
        run,
        server,
    }
}

async fn world() -> World {
    world_with(|project| vec![pin(REPOSITORY, WORKFLOW, Some("candidate"), project)]).await
}

fn fixture(kind: &str) -> Value {
    let path = format!(
        "{}/../../contracts/release/fixtures/{kind}-body.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("JSON")
}

impl World {
    fn claims(&self) -> Value {
        let now = Utc::now().timestamp();
        json!({"iss":self.issuer,"aud":"olympus","exp":now+300,"iat":now,"sub":"job",
            "repository":REPOSITORY,"ref":"refs/heads/main","job_workflow_ref":WORKFLOW,
            "environment":"candidate","run_id":"42","run_attempt":"1"})
    }

    fn sign(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("fixture-key".into());
        let key = EncodingKey::from_rsa_pem(FAKE_RSA_PRIVATE_KEY.as_bytes()).expect("fake key");
        encode(&header, claims, &key).expect("signed token")
    }

    fn token(&self) -> String {
        self.sign(&self.claims())
    }

    /// The producer fixture of `kind` for the run of this world.
    fn body(&self, kind: &str) -> Value {
        let mut body = fixture(kind);
        body["olympus_run_id"] = json!(self.run.to_string());
        body
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("router must respond");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, value)
    }

    async fn post_raw(&self, token: &str, body: Vec<u8>) -> (StatusCode, HeaderMap, Value) {
        let request = Request::builder()
            .method("POST")
            .uri(ROUTE)
            .header("host", "olympus.example.com")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body))
            .expect("request");
        self.send(request).await
    }

    async fn post(&self, token: &str, body: &Value) -> (StatusCode, Value) {
        let (status, _, value) = self.post_raw(token, body.to_string().into_bytes()).await;
        (status, value)
    }

    async fn get(&self, uri: &str, session: Option<&str>) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .uri(uri)
            .header("host", "olympus.example.com");
        if let Some(session) = session {
            request = request.header("cookie", format!("olympus_session={session}"));
        }
        let (status, _, value) = self
            .send(request.body(Body::empty()).expect("request"))
            .await;
        (status, value)
    }

    async fn member(&self, role: &str, token: &str, grant: Option<ProjectId>) {
        let member = new_id();
        sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role)")
            .bind(member).bind(member.to_string()).bind(role).execute(&self.db.app).await.expect("member");
        sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', now(), now() + interval '1 hour')")
            .bind(new_id()).bind(token.as_bytes()).bind(member).execute(&self.db.app).await.expect("session");
        if let Some(project) = grant {
            sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)")
                .bind(member)
                .bind(project.as_uuid())
                .execute(&self.db.app)
                .await
                .expect("grant");
        }
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count")
    }

    async fn rejections(&self) -> Vec<Value> {
        sqlx::query_scalar("SELECT payload FROM olympus.audit_event WHERE event_name = 'release.evidence.rejected' ORDER BY seq")
            .fetch_all(&self.db.admin)
            .await
            .expect("audit")
    }

    async fn assert_no_rows(&self) {
        assert_eq!(self.count("release_candidate").await, 0);
        assert_eq!(self.count("release_evidence").await, 0);
    }

    async fn producer_posts(&self) {
        for kind in ["build", "tests", "smoke"] {
            let (status, value) = self.post(&self.token(), &self.body(kind)).await;
            assert_eq!(status, StatusCode::ACCEPTED, "{kind}: {value}");
            assert_eq!(value["status"], "recorded");
            assert_eq!(value["qualified"], false);
            assert!(value["candidate_id"].is_string());
        }
    }

    /// The producer evidence through the route and the pair through the port.
    async fn complete(&self) {
        self.producer_posts().await;
        let verdict = seed_passed_verdict(
            &self.db,
            self.project,
            self.run,
            &sha('c'),
            &sha('d'),
            &sha('e'),
        )
        .await;
        let port = PgReleaseEvidence::new(self.db.app.clone(), self.clock.clone());
        let pair = PairEvidence {
            project: self.project,
            run: self.run,
            merged_sha: sha('a'),
            merged_tree_sha: sha('e'),
            verdict_id: verdict,
        };
        port.record_pair_evidence(&Actor::Orchestrator("orchestrator-1".into()), pair)
            .await
            .expect("pair evidence");
    }

    fn evidence_uri(&self) -> String {
        format!(
            "/api/v1/projects/{}/runs/{}/evidence",
            self.project, self.run
        )
    }

    fn candidates_uri(&self, query: &str) -> String {
        format!(
            "/api/v1/projects/{}/release-candidates{query}",
            self.project
        )
    }
}

fn code(value: &Value) -> &str {
    value["error"]["code"].as_str().unwrap_or("")
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

fn sorted(mut keys: Vec<&str>) -> Vec<&str> {
    keys.sort_unstable();
    keys
}

/// Posts the build body with altered claims and expects `401` and no row.
async fn assert_token_rejected(alter: impl FnOnce(&mut Value)) {
    let world = world().await;
    let mut claims = world.claims();
    alter(&mut claims);
    let (status, value) = world.post(&world.sign(&claims), &world.body("build")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{value}");
    assert_eq!(code(&value), "unauthenticated");
    world.assert_no_rows().await;
}

#[tokio::test]
async fn github_oidc_accepts_pinned_producer() {
    let world = world().await;
    let (status, value) = world.post(&world.token(), &world.body("build")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    assert_eq!(value["status"], "recorded");
    let stored: (String, String, String, String, i32) = sqlx::query_as(
        "SELECT producer_repository, producer_workflow, producer_ref, producer_run_id, producer_run_attempt FROM olympus.release_evidence",
    )
    .fetch_one(&world.db.admin)
    .await
    .expect("one evidence row");
    assert_eq!(
        stored,
        (
            REPOSITORY.into(),
            WORKFLOW.into(),
            "refs/heads/main".into(),
            "42".into(),
            1
        )
    );
}

#[tokio::test]
async fn other_workflow_token_is_rejected() {
    assert_token_rejected(|c| c["job_workflow_ref"] = json!(OTHER_WORKFLOW)).await;
}

#[tokio::test]
async fn other_repository_token_is_rejected() {
    assert_token_rejected(|c| c["repository"] = json!(OTHER_REPOSITORY)).await;
}

#[tokio::test]
async fn other_ref_token_is_rejected() {
    assert_token_rejected(|c| c["ref"] = json!("refs/heads/other")).await;
}

#[tokio::test]
async fn other_environment_token_is_rejected() {
    assert_token_rejected(|c| c["environment"] = json!("production")).await;
}

#[tokio::test]
async fn wrong_audience_token_is_rejected() {
    assert_token_rejected(|c| c["aud"] = json!("olympus-ci")).await;
}

#[tokio::test]
async fn expired_token_is_rejected() {
    assert_token_rejected(|c| c["exp"] = json!(Utc::now().timestamp() - 120)).await;
}

#[tokio::test]
async fn pin_without_environment_is_rejected() {
    let world = world_with(|project| vec![pin(REPOSITORY, WORKFLOW, None, project)]).await;
    let mut claims = world.claims();
    claims
        .as_object_mut()
        .expect("claims")
        .remove("environment");
    let (status, value) = world.post(&world.sign(&claims), &world.body("build")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{value}");
    world.assert_no_rows().await;
}

async fn assert_forbidden(repository: &str, workflow: &str) {
    let world =
        world_with(|project| vec![pin(repository, workflow, Some("candidate"), project)]).await;
    let mut claims = world.claims();
    claims["repository"] = json!(repository);
    claims["job_workflow_ref"] = json!(workflow);
    let (status, value) = world.post(&world.sign(&claims), &world.body("build")).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{value}");
    assert_eq!(code(&value), "forbidden");
    world.assert_no_rows().await;
    assert_eq!(
        world.rejections().await,
        [
            json!({"schema_version":1,"reason":"producer_not_trusted","target":TARGET,"kind":"build"})
        ]
    );
}

#[tokio::test]
async fn pinned_other_workflow_of_same_repository_is_forbidden() {
    assert_forbidden(REPOSITORY, OTHER_WORKFLOW).await;
}

#[tokio::test]
async fn pinned_other_repository_is_forbidden() {
    assert_forbidden(OTHER_REPOSITORY, WORKFLOW).await;
}

#[tokio::test]
async fn unknown_target_is_404() {
    let world = world().await;
    let mut body = world.body("build");
    body["target"] = json!("other-target");
    let (status, value) = world.post(&world.token(), &body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    assert_eq!(code(&value), "unknown_target");
    world.assert_no_rows().await;
}

#[tokio::test]
async fn session_cookie_is_rejected() {
    let world = world().await;
    world.member("owner", OWNER_TOKEN, None).await;
    let request = Request::builder()
        .method("POST")
        .uri(ROUTE)
        .header("host", "olympus.example.com")
        .header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture")
        .header("cookie", format!("olympus_session={OWNER_TOKEN}"))
        .header("content-type", "application/json")
        .body(Body::from(world.body("build").to_string()))
        .expect("request");
    let (status, _, value) = world.send(request).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{value}");
    assert_eq!(code(&value), "machine_credential_required");
    world.assert_no_rows().await;
}

#[tokio::test]
async fn body_producer_fields_are_rejected() {
    let world = world().await;
    for (key, value) in [
        ("producer", json!({"repository":REPOSITORY})),
        ("producer_workflow", json!(WORKFLOW)),
        ("kind", json!("pair")),
    ] {
        let mut body = world.body("build");
        body[key] = value;
        let (status, value) = world.post(&world.token(), &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{key}: {value}");
        assert_eq!(code(&value), "invalid_request");
    }
    world.assert_no_rows().await;
}

#[tokio::test]
async fn replay_returns_200_duplicate() {
    let world = world().await;
    let (status, first) = world.post(&world.token(), &world.body("build")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{first}");
    let (status, again) = world.post(&world.token(), &world.body("build")).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(
        again,
        json!({"candidate_id":first["candidate_id"],"status":"duplicate"})
    );
    assert_eq!(world.count("release_evidence").await, 1);
}

#[tokio::test]
async fn cross_project_run_is_404_unknown_run() {
    let world = world().await;
    let (_, other_run) = project_and_run(&world.db).await;
    let mut body = world.body("build");
    body["olympus_run_id"] = json!(other_run.to_string());
    let (status, value) = world.post(&world.token(), &body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    assert_eq!(code(&value), "unknown_run");
    world.assert_no_rows().await;
}

#[tokio::test]
async fn observer_of_other_project_cannot_read() {
    let world = world().await;
    let (other_project, _) = project_and_run(&world.db).await;
    world
        .member("observer", OBSERVER_TOKEN, Some(other_project))
        .await;
    for uri in [world.evidence_uri(), world.candidates_uri("")] {
        let (status, value) = world.get(&uri, Some(OBSERVER_TOKEN)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}: {value}");
        assert_eq!(code(&value), "project_not_found");
        let (status, value) = world.get(&uri, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}: {value}");
    }
}

async fn assert_marked_evidence_rejected(key: &str) {
    let world = world().await;
    let mut body = world.body("build");
    body["result"][key] = json!(true);
    let (status, value) = world.post(&world.token(), &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{value}");
    assert_eq!(code(&value), "simulated_evidence");
    world.assert_no_rows().await;
    assert_eq!(
        world.rejections().await,
        [json!({"schema_version":1,"reason":"simulated_evidence","target":TARGET,"kind":"build"})]
    );
}

#[tokio::test]
async fn simulated_evidence_is_rejected() {
    assert_marked_evidence_rejected("simulated").await;
}

#[tokio::test]
async fn estimated_evidence_is_rejected() {
    assert_marked_evidence_rejected("estimated").await;
}

#[tokio::test]
async fn projection_has_exact_field_set() {
    let world = world().await;
    world.member("owner", OWNER_TOKEN, None).await;
    world.complete().await;
    let (status, value) = world.get(&world.evidence_uri(), Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(keys(&value), ["candidate"]);
    let candidate = &value["candidate"];
    assert_eq!(
        keys(candidate),
        sorted(vec![
            "id",
            "run_id",
            "target",
            "source_sha",
            "image_digest",
            "target_revision",
            "state",
            "verification_revision",
            "verdict",
            "implementation_commit_sha",
            "qa_commit_sha",
            "smoke",
            "tests",
            "evidence",
            "created_at"
        ])
    );
    assert_eq!(keys(&candidate["verdict"]), ["qualified", "reasons"]);
    assert_eq!(
        keys(&candidate["smoke"]),
        sorted(vec![
            "image_digest",
            "result",
            "fixture_id",
            "health_status",
            "cleanup",
            "started_at",
            "finished_at"
        ])
    );
    assert_eq!(
        keys(&candidate["tests"]),
        ["failed", "passed", "skipped", "status"]
    );
    let evidence = candidate["evidence"].as_array().expect("evidence");
    assert_eq!(evidence.len(), 4);
    for row in evidence {
        assert_eq!(
            keys(row),
            sorted(vec![
                "kind",
                "status",
                "producer_run_id",
                "producer_run_attempt",
                "observed_at"
            ])
        );
    }
    let text = value.to_string();
    for hidden in [
        "candidate-build.yml",
        "refs/heads/main",
        "olympus-orchestrator",
    ] {
        assert!(!text.contains(hidden), "{hidden} leaked");
    }
}

#[tokio::test]
async fn projection_exposes_commit_shas_and_smoke_record() {
    let world = world().await;
    world.member("owner", OWNER_TOKEN, None).await;
    world.complete().await;
    let (_, value) = world.get(&world.evidence_uri(), Some(OWNER_TOKEN)).await;
    let candidate = &value["candidate"];
    assert_eq!(candidate["state"], "complete");
    assert_eq!(candidate["verdict"], json!({"qualified":true,"reasons":[]}));
    assert_eq!(candidate["implementation_commit_sha"], sha('c'));
    assert_eq!(candidate["qa_commit_sha"], sha('d'));
    let record = fixture("smoke")["result"].clone();
    assert_eq!(
        candidate["smoke"],
        json!({"image_digest":record["image_digest_run"],"result":"passed",
            "fixture_id":record["fixture_id"],"health_status":200,"cleanup":"removed",
            "started_at":record["started_at"],"finished_at":record["finished_at"]})
    );
    assert_eq!(
        candidate["tests"],
        json!({"passed":3,"failed":0,"skipped":0,"status":"passed"})
    );
}

#[tokio::test]
async fn observer_sees_projection() {
    let world = world().await;
    world
        .member("observer", OBSERVER_TOKEN, Some(world.project))
        .await;
    world.producer_posts().await;
    let (status, value) = world.get(&world.evidence_uri(), Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["candidate"]["run_id"], world.run.to_string());
    let (status, list) = world
        .get(&world.candidates_uri(""), Some(OBSERVER_TOKEN))
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["candidates"], json!([value["candidate"]]));
}

#[tokio::test]
async fn run_without_candidate_is_null() {
    let world = world().await;
    world.member("owner", OWNER_TOKEN, None).await;
    let (status, value) = world.get(&world.evidence_uri(), Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value, json!({"candidate":null}));
    let unknown = format!(
        "/api/v1/projects/{}/runs/{}/evidence",
        world.project,
        new_id()
    );
    let (status, value) = world.get(&unknown, Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    assert_eq!(code(&value), "run_not_found");
}

#[tokio::test]
async fn candidate_list_limit_default_and_range() {
    let world = world().await;
    world.member("owner", OWNER_TOKEN, None).await;
    sqlx::query("INSERT INTO olympus.release_candidate (id, project_id, run_id, target_id, source_sha, image_digest, created_at, updated_at) SELECT gen_random_uuid(), $1, $2, t.id, repeat('a', 40), 'sha256:' || lpad(n::text, 64, '0'), $3 + n * interval '1 second', $3 FROM olympus.release_target t, generate_series(1, 101) n WHERE t.project_id = $1")
        .bind(world.project.as_uuid())
        .bind(world.run.as_uuid())
        .bind(now())
        .execute(&world.db.admin)
        .await
        .expect("101 candidates");
    let newest = format!("sha256:{:0>64}", 101);
    for (query, expected) in [
        ("", 100),
        ("?limit=1", 1),
        ("?limit=100", 100),
        ("?target=constant-learning-production&limit=2", 2),
    ] {
        let (status, value) = world
            .get(&world.candidates_uri(query), Some(OWNER_TOKEN))
            .await;
        assert_eq!(status, StatusCode::OK, "{query}: {value}");
        let list = value["candidates"].as_array().expect("candidates");
        assert_eq!(list.len(), expected, "{query}");
        assert_eq!(list[0]["image_digest"], newest, "{query}");
    }
    let (status, value) = world
        .get(&world.candidates_uri("?target=unknown"), Some(OWNER_TOKEN))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value, json!({"candidates":[]}));
    for query in ["?limit=0", "?limit=101", "?limit=ten"] {
        let (status, value) = world
            .get(&world.candidates_uri(query), Some(OWNER_TOKEN))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}: {value}");
        assert_eq!(code(&value), "invalid_request");
    }
}

#[tokio::test]
async fn oversized_body_is_413() {
    let world = world().await;
    let mut body = world.body("build").to_string().into_bytes();
    body.resize(16_385, b' ');
    let (status, _, value) = world.post_raw(&world.token(), body.clone()).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{value}");
    assert_eq!(code(&value), "payload_too_large");
    world.assert_no_rows().await;
    body.truncate(16_384);
    let (status, _, value) = world.post_raw(&world.token(), body).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
}

#[tokio::test]
async fn eleventh_rapid_request_is_429() {
    let world = world().await;
    let token = world.token();
    for _ in 0..10 {
        let (status, value) = world.post(&token, &json!({})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{value}");
    }
    let (status, headers, value) = world.post_raw(&token, b"{}".to_vec()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{value}");
    assert_eq!(code(&value), "rate_limited");
    assert!(headers.get("retry-after").is_some());
}

#[tokio::test]
async fn producer_fixtures_are_accepted() {
    let world = world().await;
    world.producer_posts().await;
    assert_eq!(world.count("release_candidate").await, 1);
    assert_eq!(world.count("release_evidence").await, 3);
}

#[tokio::test]
async fn admin_registers_release_target() {
    let db = TestDb::fresh().await;
    let (project, _) = project_and_run(&db).await;
    let slug: String = sqlx::query_scalar("SELECT slug FROM olympus.project WHERE id = $1")
        .bind(project.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("slug");
    let file = format!(
        "{}/../../contracts/release/targets/constant-learning-production.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let url = db.url_for("olympus_app", &db.name);
    let admin = |slug: &str| {
        Command::new(env!("CARGO_BIN_EXE_olympus-admin"))
            .args(["register-release-target", "--slug", slug, "--file", &file])
            .env("OLYMPUS_DATABASE_URL", &url)
            .env("OLYMPUS_DB_POOL_MAX", "2")
            .output()
            .expect("run olympus-admin")
    };
    for created in [true, false] {
        let output = admin(&slug);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let line: Value = serde_json::from_slice(&output.stdout).expect("one JSON line");
        assert_eq!(
            line,
            json!({"event":"release_target_registered","project_id":project.to_string(),"target_id":TARGET,"created":created})
        );
    }
    let output = admin("no-such-project");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

/// Removes the claim when `value` is `None`, otherwise replaces it.
fn set_claim(claims: &mut Value, key: &str, value: Option<Value>) {
    let claims = claims.as_object_mut().expect("claims");
    match value {
        Some(value) => claims.insert(key.into(), value),
        None => claims.remove(key),
    };
}

/// Posts the build body once per case and expects `401` and no row for each.
async fn assert_claims_rejected(cases: &[(&str, Option<Value>)]) {
    let world = world().await;
    let mut accepted = Vec::new();
    for (key, value) in cases {
        let mut claims = world.claims();
        set_claim(&mut claims, key, value.clone());
        let (status, _) = world.post(&world.sign(&claims), &world.body("build")).await;
        if status != StatusCode::UNAUTHORIZED {
            accepted.push(format!("{key}={value:?}: {status}"));
        }
    }
    assert_eq!(accepted, Vec::<String>::new());
    world.assert_no_rows().await;
}

#[tokio::test]
async fn token_with_bad_run_id_is_rejected() {
    assert_claims_rejected(&[
        ("run_id", None),
        ("run_id", Some(json!("forty-two"))),
        ("run_id", Some(json!("0"))),
    ])
    .await;
}

#[tokio::test]
async fn token_with_bad_run_attempt_is_rejected() {
    assert_claims_rejected(&[
        ("run_attempt", None),
        ("run_attempt", Some(json!("first"))),
        ("run_attempt", Some(json!("0"))),
    ])
    .await;
}

#[tokio::test]
async fn token_without_issuer_is_rejected() {
    assert_claims_rejected(&[("iss", None)]).await;
}

#[tokio::test]
async fn token_without_audience_is_rejected() {
    assert_claims_rejected(&[("aud", None)]).await;
}
