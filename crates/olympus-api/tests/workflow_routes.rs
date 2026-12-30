//! `GET` and `POST /api/v1/projects/{id}/workflow`.

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::workflow::{agent_graph::agent_delivery_graph, graph::WorkflowGraph};
use olympus_platform::clock::SystemClock;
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

fn uri(project: &str) -> String {
    format!("/api/v1/projects/{project}/workflow")
}

async fn read(db: &TestDb, project: &str, token: &str) -> (StatusCode, Value) {
    send(db, "GET", &uri(project), Some(token), None, "").await
}

async fn publish(db: &TestDb, project: &str, expected: i32, graph: &Value) -> (StatusCode, Value) {
    let body = json!({"expected_revision":expected,"graph":graph}).to_string();
    send(
        db,
        "POST",
        &uri(project),
        Some(OWNER_TOKEN),
        Some(CSRF),
        &body,
    )
    .await
}

fn default_graph() -> Value {
    serde_json::to_value(WorkflowGraph::default_graph()).expect("graph")
}

async fn revisions(db: &TestDb) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM olympus.workflow_revision")
        .fetch_one(&db.admin)
        .await
        .expect("count")
}

#[tokio::test]
async fn owner_and_observer_read_the_latest_revision() {
    let db = setup().await;
    let id = project(&db).await;
    let (status, body) = read(&db, &id, OWNER_TOKEN).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"revision":1,"graph":default_graph()}));
    sqlx::query("INSERT INTO project_grant (member_id, project_id) SELECT id, $1::uuid FROM member WHERE role = 'observer'::member_role")
        .bind(&id)
        .execute(&db.app)
        .await
        .expect("grant");
    let (status, body) = read(&db, &id, OBSERVER_TOKEN).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["revision"], 1);
}

#[tokio::test]
async fn a_foreign_or_unknown_project_is_not_found() {
    let db = setup().await;
    let id = project(&db).await;
    let (status, body) = read(&db, &id, OBSERVER_TOKEN).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "project_not_found");
    for unknown in [new_id().to_string(), "nonsense".to_owned()] {
        let (status, body) = read(&db, &unknown, OWNER_TOKEN).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        let (status, body) = publish(&db, &unknown, 1, &default_graph()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["error"]["code"], "project_not_found");
    }
}

#[tokio::test]
async fn owner_publishes_the_next_revision_and_earlier_ones_stay() {
    let db = setup().await;
    let id = project(&db).await;
    let mut graph = default_graph();
    graph["nodes"][0]["title"] = json!("Explore the repository");
    let (status, body) = publish(&db, &id, 1, &graph).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body, json!({"revision":2,"graph":graph}));
    let (_, body) = read(&db, &id, OWNER_TOKEN).await;
    assert_eq!(body, json!({"revision":2,"graph":graph}));
    assert_eq!(revisions(&db).await, 2);
}

#[tokio::test]
async fn a_stale_expected_revision_is_a_conflict() {
    let db = setup().await;
    let id = project(&db).await;
    let (status, _) = publish(&db, &id, 1, &default_graph()).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = publish(&db, &id, 1, &default_graph()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "revision_conflict");
    assert_eq!(body["error"]["current_revision"], 2);
    assert_eq!(revisions(&db).await, 2);
}

#[tokio::test]
async fn an_invalid_graph_lists_its_errors() {
    let db = setup().await;
    let id = project(&db).await;
    let mut graph = default_graph();
    graph["edges"]
        .as_array_mut()
        .expect("edges")
        .push(json!({"from":"deploy","to":"context","kind":"next","max_iterations":null}));
    let (status, body) = publish(&db, &id, 1, &graph).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "invalid_graph");
    assert!(
        !body["error"]["errors"]
            .as_array()
            .expect("errors")
            .is_empty(),
        "{body}"
    );
    assert_eq!(revisions(&db).await, 1);
}

#[tokio::test]
async fn a_deploy_without_the_production_approval_is_refused() {
    let db = setup().await;
    let id = project(&db).await;
    let mut graph = default_graph();
    // `ci` leads straight to `deploy`.
    graph["nodes"]
        .as_array_mut()
        .expect("nodes")
        .retain(|node| node["key"] != "approval");
    let edges = graph["edges"].as_array_mut().expect("edges");
    edges.retain(|edge| edge["from"] != "approval" && edge["to"] != "approval");
    edges.push(json!({"from":"ci","to":"deploy","kind":"next","max_iterations":null}));
    let (status, body) = publish(&db, &id, 1, &graph).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "invalid_graph");
    assert_eq!(revisions(&db).await, 1);
}

#[tokio::test]
async fn only_the_owner_with_csrf_publishes() {
    let db = setup().await;
    let id = project(&db).await;
    let input = json!({"expected_revision":1,"graph":default_graph()}).to_string();
    let cases = [
        (Some(OBSERVER_TOKEN), Some(CSRF), 403, "forbidden"),
        (Some(OWNER_TOKEN), None, 403, "csrf_failed"),
        (None, Some(CSRF), 401, "unauthenticated"),
    ];
    for (token, csrf, status, code) in cases {
        let (actual, body) = send(&db, "POST", &uri(&id), token, csrf, &input).await;
        assert_eq!(actual.as_u16(), status, "{body}");
        assert_eq!(body["error"]["code"], code);
    }
    assert_eq!(revisions(&db).await, 1);
}

fn delivery_graph() -> Value {
    serde_json::to_value(agent_delivery_graph()).expect("graph")
}

/// The graph without the node: what led to it now leads to what followed it.
fn without(mut graph: Value, key: &str) -> Value {
    graph["nodes"]
        .as_array_mut()
        .expect("nodes")
        .retain(|node| node["key"] != key);
    let edges = graph["edges"].as_array_mut().expect("edges");
    let ends = |from: &str, to: &str| -> Vec<Value> {
        edges
            .iter()
            .filter(|edge| edge["kind"] == "next" && edge[from] == key)
            .map(|edge| edge[to].clone())
            .collect()
    };
    let (sources, targets) = (ends("to", "from"), ends("from", "to"));
    edges.retain(|edge| edge["from"] != key && edge["to"] != key);
    for from in &sources {
        for to in &targets {
            edges.push(json!({"from":from,"to":to,"kind":"next","max_iterations":null}));
        }
    }
    graph
}

async fn refused(db: &TestDb, project: &str, graph: &Value, naming: &str) {
    let (status, body) = publish(db, project, 1, graph).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{naming}: {body}");
    assert_eq!(body["error"]["code"], "invalid_graph");
    let message = body["error"]["message"].as_str().expect("message");
    assert!(message.contains(naming), "{naming}: {message}");
}

#[tokio::test]
async fn the_delivery_graph_is_published() {
    let db = setup().await;
    let id = project(&db).await;
    let (status, body) = publish(&db, &id, 1, &delivery_graph()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn a_merge_keeps_the_oracle_review_and_every_gate() {
    let db = setup().await;
    let id = project(&db).await;
    refused(
        &db,
        &id,
        &without(delivery_graph(), "oracle_review"),
        "oracle review before gate_implementation",
    )
    .await;
    for (node, naming) in [
        ("paired_verify", "paired_verification"),
        ("gate_implementation", "gate_implementation"),
        ("gate_tests", "gate_tests"),
        ("ci", "operation ci"),
        ("ci_gate", "ci_gate"),
    ] {
        refused(&db, &id, &without(delivery_graph(), node), naming).await;
    }
    // A gate under another key decides nothing.
    let renamed = delivery_graph()
        .to_string()
        .replace("\"gate_tests\"", "\"tests_gate\"");
    let renamed: Value = serde_json::from_str(&renamed).expect("graph");
    refused(&db, &id, &renamed, "gate_tests").await;
    assert_eq!(revisions(&db).await, 1);
}

#[tokio::test]
async fn unknown_roles_and_operations_are_refused() {
    let db = setup().await;
    let id = project(&db).await;
    let mut graph = default_graph();
    graph["nodes"][0]["role"] = json!("wizard");
    refused(&db, &id, &graph, "unknown agent role: context").await;
    let mut graph = default_graph();
    graph["nodes"][0]["role"] = Value::Null;
    refused(&db, &id, &graph, "unknown agent role: context").await;
    let mut graph = default_graph();
    graph["nodes"][7]["config"] = json!({"operation":"format_disk"});
    refused(&db, &id, &graph, "unknown operation: ci").await;
    assert_eq!(revisions(&db).await, 1);
}
