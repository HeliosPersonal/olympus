//! `GET /api/v1/projects/{id}/profiles` and `POST .../profiles/{role}`.

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::profiles::RoleProfiles;
use olympus_domain::{
    agent_contract::{ClientKind, Effort, ToolName},
    domain::actor::Actor,
    profiles::{FailoverPolicy, NewProfile, ProfileBudget},
    workflow::roles::Role,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::profiles::PgRoleProfiles;
use olympus_testkit::{TestDb, new_id};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const OWNER_TOKEN: &str = "owner-session-token";
const OBSERVER_TOKEN: &str = "observer-session-token";
const CSRF: &str = "csrf-fixture";

async fn send(
    db: &TestDb,
    method: &str,
    uri: &str,
    token: Option<&str>,
    csrf: Option<&str>,
    body: &str,
) -> (StatusCode, Value) {
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let app = build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "olympus.example.com")
        .header("origin", "https://olympus.example.com")
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("cookie", format!("olympus_session={token}"));
    }
    if let Some(csrf) = csrf {
        request = request.header("x-csrf-token", csrf);
    }
    let response = app
        .oneshot(request.body(Body::from(body.to_owned())).expect("request"))
        .await
        .expect("router must respond");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body");
    (
        status,
        serde_json::from_slice(&bytes).expect("response must contain JSON"),
    )
}

async fn add_member(db: &TestDb, role: &str, token: &str) {
    let member = new_id();
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role)")
        .bind(member).bind(member.to_string()).bind(role).execute(&db.app).await.expect("member");
    sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, $4, now(), now() + interval '1 hour')")
        .bind(new_id()).bind(token.as_bytes()).bind(member).bind(CSRF).execute(&db.app).await.expect("session");
}

async fn setup() -> TestDb {
    let db = TestDb::fresh().await;
    add_member(&db, "owner", OWNER_TOKEN).await;
    add_member(&db, "observer", OBSERVER_TOKEN).await;
    db
}

async fn project(db: &TestDb) -> String {
    let body = json!({"slug":"flow","name":"Flow"}).to_string();
    let (status, body) = send(
        db,
        "POST",
        "/api/v1/projects",
        Some(OWNER_TOKEN),
        Some(CSRF),
        &body,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["project"]["id"].as_str().expect("id").to_owned()
}

async fn seed(db: &TestDb, project: &str) {
    let profile = NewProfile {
        project_id: project.parse().expect("project id"),
        role: Role::Developer,
        profile_key: "developer".into(),
        client: ClientKind::ClaudeCode,
        model: "claude-sonnet-5".into(),
        effort: Some(Effort::Medium),
        instructions: "Implement the brief.".into(),
        tools: vec![ToolName::Read, ToolName::Edit],
        budget: ProfileBudget {
            max_turns: 20,
            max_tokens: Some(100_000),
            max_wall_ms: 600_000,
            max_run_tokens: None,
        },
        failover: FailoverPolicy {
            allow_account_failover: true,
            allow_runtime_failover: false,
        },
    };
    PgRoleProfiles::new(db.app.clone(), Arc::new(SystemClock))
        .publish(&Actor::Machine("fixture".into()), profile)
        .await
        .expect("seed profile");
}

fn list_uri(project: &str) -> String {
    format!("/api/v1/projects/{project}/profiles")
}

async fn list(db: &TestDb, project: &str, token: &str) -> (StatusCode, Value) {
    send(db, "GET", &list_uri(project), Some(token), None, "").await
}

fn edit(expected: i32) -> Value {
    json!({"expected_revision":expected,"model":"claude-haiku-4-5","effort":"high","instructions":"Keep it small."})
}

async fn publish(db: &TestDb, project: &str, role: &str, body: &Value) -> (StatusCode, Value) {
    let uri = format!("{}/{role}", list_uri(project));
    send(
        db,
        "POST",
        &uri,
        Some(OWNER_TOKEN),
        Some(CSRF),
        &body.to_string(),
    )
    .await
}

async fn revisions(db: &TestDb) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM olympus.role_profile_revision")
        .fetch_one(&db.admin)
        .await
        .expect("count")
}

#[tokio::test]
async fn every_role_is_listed_with_its_latest_profile_or_null() {
    let db = setup().await;
    let id = project(&db).await;
    seed(&db, &id).await;
    let (status, body) = list(&db, &id, OWNER_TOKEN).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let developer = json!({"profile_key":"developer","revision":1,"client":"claude_code","model":"claude-sonnet-5","effort":"medium","instructions":"Implement the brief.","tools":["read","edit"],"budget":{"max_turns":20,"max_tokens":100000,"max_wall_ms":600000,"max_run_tokens":null}});
    assert_eq!(
        body,
        json!({"roles":[
            {"role":"explorer","profile":null},
            {"role":"analyst","profile":null},
            {"role":"developer","profile":developer},
            {"role":"qa","profile":null},
            {"role":"oracle","profile":null},
        ]})
    );
}

#[tokio::test]
async fn a_publish_keeps_tools_budget_and_failover() {
    let db = setup().await;
    let id = project(&db).await;
    seed(&db, &id).await;
    let mut wider = edit(1);
    wider["tools"] = json!(["read", "search", "edit", "test"]);
    wider["budget"] =
        json!({"max_turns":200,"max_tokens":null,"max_wall_ms":7200000,"max_run_tokens":null});
    let (status, body) = publish(&db, &id, "developer", &wider).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["role"], "developer");
    let profile = &body["profile"];
    assert_eq!(profile["revision"], 2);
    assert_eq!(profile["model"], "claude-haiku-4-5");
    assert_eq!(profile["effort"], "high");
    assert_eq!(profile["instructions"], "Keep it small.");
    assert_eq!(profile["tools"], json!(["read", "edit"]));
    assert_eq!(profile["budget"]["max_turns"], 20);
    let failover: Value =
        sqlx::query_scalar("SELECT failover FROM olympus.role_profile_revision WHERE revision = 2")
            .fetch_one(&db.admin)
            .await
            .expect("failover");
    assert_eq!(failover["allow_account_failover"], true);
    let (_, listed) = list(&db, &id, OWNER_TOKEN).await;
    assert_eq!(&listed["roles"][2]["profile"], profile);
}

#[tokio::test]
async fn a_stale_revision_a_missing_profile_and_bad_values_are_refused() {
    let db = setup().await;
    let id = project(&db).await;
    seed(&db, &id).await;
    let (status, body) = publish(&db, &id, "developer", &edit(7)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "revision_conflict");
    assert_eq!(body["error"]["current_revision"], 1);
    let (status, body) = publish(&db, &id, "qa", &edit(1)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "profile_missing");
    let mut bad = edit(1);
    bad["instructions"] = json!("");
    let (status, body) = publish(&db, &id, "developer", &bad).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "invalid_profile");
    let (status, body) = publish(&db, &id, "owner", &edit(1)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(revisions(&db).await, 1);
}

#[tokio::test]
async fn only_the_owner_publishes_and_foreign_projects_are_not_found() {
    let db = setup().await;
    let id = project(&db).await;
    seed(&db, &id).await;
    let uri = format!("{}/developer", list_uri(&id));
    let input = edit(1).to_string();
    let cases = [
        (Some(OBSERVER_TOKEN), Some(CSRF), 403, "forbidden"),
        (Some(OWNER_TOKEN), None, 403, "csrf_failed"),
        (None, Some(CSRF), 401, "unauthenticated"),
    ];
    for (token, csrf, status, code) in cases {
        let (actual, body) = send(&db, "POST", &uri, token, csrf, &input).await;
        assert_eq!(actual.as_u16(), status, "{body}");
        assert_eq!(body["error"]["code"], code);
    }
    let (status, body) = list(&db, &id, OBSERVER_TOKEN).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let unknown = new_id().to_string();
    let (status, body) = list(&db, &unknown, OWNER_TOKEN).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = publish(&db, &unknown, "developer", &edit(1)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "project_not_found");
    assert_eq!(revisions(&db).await, 1);
}
