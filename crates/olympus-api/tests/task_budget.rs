//! AC-17 task budget (portal-parity T15): the owner saves a cost limit and the next start gets it.

#[path = "task_intake/support.rs"]
#[allow(dead_code)]
mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use support::{OBSERVER, OWNER, REVISION, World, field_names, refusal};

async fn set(w: &World, task: &str, budget: Value) -> (StatusCode, Value) {
    w.post(
        &format!("/tasks/{task}/budget"),
        json!({ "budget_usd_micros": budget }),
    )
    .await
}

async fn saved(w: &World, task: &str) -> Value {
    let (status, body) = w.get(&format!("/tasks/{task}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["task"]["budget_usd_micros"].clone()
}

fn start_body() -> Value {
    json!({"expected_task_revision":2,"source_revision":REVISION})
}

/// The cost limit of the only run of the task.
async fn run_limit(w: &World, run: &str) -> Value {
    sqlx::query_scalar::<_, Value>("SELECT budget FROM olympus.run WHERE id=$1::uuid")
        .bind(run)
        .fetch_one(&w.db.admin)
        .await
        .expect("the run")["max_cost_usd_micros"]
        .clone()
}

fn run_id(response: &(StatusCode, Value)) -> &str {
    response.1["run"]["id"].as_str().expect("run id")
}

#[tokio::test]
async fn the_owner_sets_and_clears_the_budget() {
    let w = World::new().await;
    let task = w.create("Fix login").await;
    assert!(saved(&w, &task).await.is_null());

    let (status, body) = set(&w, &task, json!(1_500_000)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["budget_usd_micros"], 1_500_000);
    // The limit is not part of the brief, so an edit in progress stays current.
    assert_eq!(body["task"]["revision"], 1);
    assert_eq!(saved(&w, &task).await, 1_500_000);
    let (_, list) = w.get("/tasks").await;
    assert_eq!(list["tasks"][0]["budget_usd_micros"], 1_500_000);

    let (status, body) = set(&w, &task, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["task"]["budget_usd_micros"].is_null());
    assert!(saved(&w, &task).await.is_null());
}

#[tokio::test]
async fn invalid_budgets_and_callers_are_refused() {
    let w = World::new().await;
    let task = w.create("Fix login").await;
    for bad in [json!(0), json!(-1), json!(1.5), json!("5"), json!(u64::MAX)] {
        let response = set(&w, &task, bad.clone()).await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{bad}");
        assert_eq!(field_names(&response.1), ["budget_usd_micros"], "{bad}");
    }
    // A body without the field is not a request to clear the limit.
    let response = w.post(&format!("/tasks/{task}/budget"), json!({})).await;
    assert_eq!(refusal(&response), (422, "invalid_request"));

    let tail = format!("/tasks/{task}/budget");
    let body = json!({"budget_usd_micros":1}).to_string();
    let response = w
        .request("POST", &w.path(&tail), Some(OBSERVER), None, body.clone())
        .await;
    assert_eq!(refusal(&response), (403, "forbidden"));
    let response = w
        .request("POST", &w.path(&tail), None, None, body.clone())
        .await;
    assert_eq!(response.0, StatusCode::UNAUTHORIZED);
    let foreign = format!("/api/v1/projects/{}{tail}", w.other);
    let response = w
        .request("POST", &foreign, Some(OWNER), None, body.clone())
        .await;
    assert_eq!(refusal(&response), (404, "task_not_found"));
    assert!(saved(&w, &task).await.is_null());

    let (status, cancelled) = w.post(&format!("/tasks/{task}/cancel"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    let response = set(&w, &task, json!(1)).await;
    assert_eq!(refusal(&response), (409, "task_cancelled"));
}

#[tokio::test]
async fn a_start_without_a_limit_uses_the_saved_one() {
    let w = World::new().await;
    let task = w.queued("Fix login", 3).await;
    let (status, body) = set(&w, &task, json!(2_000_000)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let first = w.start(&task, Some("key"), start_body()).await;
    assert_eq!(first.0, StatusCode::CREATED, "{}", first.1);
    assert_eq!(run_limit(&w, run_id(&first)).await, 2_000_000);

    // A running run keeps its budget, and a repeat of the start is still the same request.
    let (status, body) = set(&w, &task, json!(3_000_000)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let replay = w.start(&task, Some("key"), start_body()).await;
    assert_eq!(replay.0, StatusCode::OK, "{}", replay.1);
    assert_eq!(run_id(&replay), run_id(&first));
    assert_eq!(run_limit(&w, run_id(&first)).await, 2_000_000);
}

#[tokio::test]
async fn an_explicit_limit_wins_and_no_limit_stays_none() {
    let w = World::new().await;
    let limited = w.queued("Fix login", 3).await;
    set(&w, &limited, json!(2_000_000)).await;
    let mut body = start_body();
    body["budget"] = json!({"schema_version":1,"max_wall_clock_ms":7_200_000,"max_attempts_per_step":3,"max_cost_usd_micros":5});
    let started = w.start(&limited, Some("explicit"), body).await;
    assert_eq!(started.0, StatusCode::CREATED, "{}", started.1);
    assert_eq!(run_limit(&w, run_id(&started)).await, 5);

    let open = w.queued("Fix logout", 3).await;
    let started = w.start(&open, Some("none"), start_body()).await;
    assert_eq!(started.0, StatusCode::CREATED, "{}", started.1);
    assert!(run_limit(&w, run_id(&started)).await.is_null());
}
