use axum::{
    Extension,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::app::{AppState, build_router};
use olympus_core::{
    clock::SystemClock,
    domain::actor::Actor,
    ids::{MemberId, new_id},
    testing::{TestDb, fixtures::insert_task},
    workflow::seed::create_project_with_default_workflow,
};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

fn owner() -> Actor {
    Actor::Owner(MemberId(new_id()))
}
fn body(task: impl std::fmt::Display) -> Value {
    json!({"task_id":task.to_string(),"expected_task_revision":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}})
}
async fn send(
    db: &TestDb,
    project: impl std::fmt::Display,
    actor: Option<Actor>,
    key: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut app = build_router(AppState::new(db.app.clone(), Arc::new(SystemClock)));
    if let Some(actor) = actor {
        app = app.layer(Extension(actor));
    }
    let mut request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/projects/{project}/runs"))
        .header("content-type", "application/json");
    if let Some(key) = key {
        request = request.header("Idempotency-Key", key);
    }
    let response = app
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}
async fn setup() -> (
    TestDb,
    olympus_core::ids::ProjectId,
    olympus_core::ids::TaskId,
) {
    let db = TestDb::fresh().await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "route-test",
        "Route",
        &owner(),
    )
    .await
    .unwrap();
    let task = insert_task(&db, project, "TASK-1", "Task").await;
    (db, project, task.id)
}
#[tokio::test]
async fn route_returns_201_then_200_and_conflict() {
    let (db, project, task) = setup().await;
    let input = body(task);
    let (status, first) = send(&db, project, Some(owner()), Some("key"), input.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(first["replayed"], false);
    assert_eq!(first["run"]["project_id"], project.to_string());
    assert_eq!(first["run"]["task_id"], task.to_string());
    assert_eq!(first["run"]["workflow_key"], "default");
    assert_eq!(first["run"]["workflow_revision"], 1);
    assert_eq!(first["run"]["semantics_version"], 1);
    assert_eq!(first["run"]["status"], "running");
    assert_eq!(first["steps"].as_array().unwrap().len(), 10);
    assert_eq!(first["steps"][0]["node_key"], "context");
    assert_eq!(first["steps"][0]["status"], "ready");
    let (status, replay) = send(&db, project, Some(owner()), Some("key"), input.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let mut expected = first;
    expected["replayed"] = json!(true);
    assert_eq!(replay, expected);
    let mut changed = input;
    changed["source_revision"] = json!("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    let (status, result) = send(&db, project, Some(owner()), Some("key"), changed).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(result["error"]["code"], "idempotency_key_conflict");
}
#[tokio::test]
async fn auth_precedes_validation_and_validation_precedes_lookup() {
    let (db, project, task) = setup().await;
    let invalid = json!({});
    let (status, result) = send(&db, project, None, None, invalid.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(result, json!({"error":{"code":"unauthenticated"}}));
    for actor in [
        Actor::Observer(MemberId(new_id())),
        Actor::Machine("m".into()),
        Actor::Orchestrator("o".into()),
        Actor::System,
    ] {
        let (status, result) = send(&db, project, Some(actor), None, invalid.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(result, json!({"error":{"code":"forbidden"}}));
    }
    for key in [None, Some("bad key")] {
        let (status, result) = send(&db, project, Some(owner()), key, body(task)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(result["error"]["code"], "invalid_request");
        assert!(result["error"]["fields"].is_array());
    }
    let mut invalid = body(task);
    invalid["source_revision"] = json!("bad");
    let (status, result) = send(&db, project, Some(owner()), Some("key"), invalid).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(result["error"]["code"], "invalid_request");
    assert!(
        result["error"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["field"] == "source_revision")
    );
}
