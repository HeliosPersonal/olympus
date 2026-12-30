//! `POST /api/v1/projects` and the repository of `GET /api/v1/projects`.

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_platform::clock::SystemClock;
use olympus_testkit::{TestDb, new_id};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

const OWNER_TOKEN: &str = "owner-session-token";
const OBSERVER_TOKEN: &str = "observer-session-token";
const CSRF: &str = "csrf-fixture";
const URI: &str = "/api/v1/projects";

async fn send(
    db: &TestDb,
    method: &str,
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
        .uri(URI)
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

async fn create(db: &TestDb, body: Value) -> (StatusCode, Value) {
    send(db, "POST", Some(OWNER_TOKEN), Some(CSRF), &body.to_string()).await
}

async fn list(db: &TestDb) -> Value {
    let (status, body) = send(db, "GET", Some(OWNER_TOKEN), None, "").await;
    assert_eq!(status, StatusCode::OK);
    body["projects"].clone()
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

async fn project_count(db: &TestDb) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM olympus.project")
        .fetch_one(&db.admin)
        .await
        .expect("count")
}

#[tokio::test]
async fn owner_creates_a_project_with_the_default_workflow() {
    let db = setup().await;
    let (status, body) = create(&db, json!({"slug":"new-one","name":"New one"})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["project"]["id"].as_str().expect("id").to_owned();
    assert_eq!(
        body,
        json!({"project":{"id":id,"slug":"new-one","name":"New one"}})
    );
    let workflows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.workflow_revision WHERE project_id = $1::uuid AND workflow_key = 'default'",
    )
    .bind(&id)
    .fetch_one(&db.admin)
    .await
    .expect("workflow");
    assert_eq!(workflows, 1);
    assert_eq!(
        list(&db).await,
        json!([{"id":id,"slug":"new-one","name":"New one","repository":null}])
    );
}

#[tokio::test]
async fn list_shows_the_bound_repository() {
    let db = setup().await;
    let (_, body) = create(&db, json!({"slug":"bound","name":"Bound"})).await;
    let id = body["project"]["id"].as_str().expect("id").to_owned();
    sqlx::query("INSERT INTO olympus.project_repository (project_id, repository, ci_workflow, updated_at) VALUES ($1::uuid, 'acme/bound', 'ci.yml', now())")
        .bind(&id)
        .execute(&db.admin)
        .await
        .expect("repository");
    assert_eq!(list(&db).await[0]["repository"], "acme/bound");
}

#[tokio::test]
async fn existing_slug_is_a_conflict() {
    let db = setup().await;
    let (status, _) = create(&db, json!({"slug":"twice","name":"First"})).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = create(&db, json!({"slug":"twice","name":"Second"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "project_exists");
    assert_eq!(list(&db).await[0]["name"], "First");
    assert_eq!(project_count(&db).await, 1);
}

#[tokio::test]
async fn bad_values_name_their_fields() {
    let db = setup().await;
    let cases = [
        (json!({"slug":"Bad Slug","name":"Fine"}), vec!["slug"]),
        (json!({"slug":"fine","name":"   "}), vec!["name"]),
        (
            json!({"slug":"-x","name":"n".repeat(201)}),
            vec!["slug", "name"],
        ),
        (json!({}), vec!["slug", "name"]),
    ];
    for (input, expected) in cases {
        let (status, body) = create(&db, input.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{input}");
        assert_eq!(body["error"]["code"], "invalid_request");
        let fields: Vec<&str> = body["error"]["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .map(|f| f["field"].as_str().expect("field"))
            .collect();
        assert_eq!(fields, expected, "{input}");
    }
    let (status, body) = send(&db, "POST", Some(OWNER_TOKEN), Some(CSRF), "{").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["fields"][0]["field"], "body");
    assert_eq!(project_count(&db).await, 0);
}

#[tokio::test]
async fn only_the_owner_with_csrf_creates() {
    let db = setup().await;
    let input = json!({"slug":"denied","name":"Denied"}).to_string();
    let cases = [
        (Some(OBSERVER_TOKEN), Some(CSRF), 403, "forbidden"),
        (Some(OWNER_TOKEN), None, 403, "csrf_failed"),
        (None, Some(CSRF), 401, "unauthenticated"),
    ];
    for (token, csrf, status, code) in cases {
        let (actual, body) = send(&db, "POST", token, csrf, &input).await;
        assert_eq!(actual.as_u16(), status, "{body}");
        assert_eq!(body["error"]["code"], code);
    }
    assert_eq!(project_count(&db).await, 0);
}
