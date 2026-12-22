//! Start, run cancel, task cancel and rerun.

use axum::http::StatusCode;
use olympus_domain::workflow::{failure::FailureClass, step_result::StepResult};
use serde_json::{Value, json};

use crate::support::{REVISION, World, field_names, refusal};

fn start_body(revision: i32) -> Value {
    json!({"expected_task_revision":revision,"source_revision":REVISION})
}

#[tokio::test]
async fn start_route_runs_queued_task() {
    let w = World::new().await;
    let draft = w.create("Draft").await;
    let response = w.start(&draft, Some("draft"), start_body(1)).await;
    assert_eq!(refusal(&response), (409, "invalid_state"));

    let task = w.queued("Fix login", 1).await;
    let response = w.start(&task, Some("stale"), start_body(1)).await;
    assert_eq!(refusal(&response), (409, "stale_task_revision"));
    assert_eq!(response.1["error"]["current_revision"], 2);
    assert_eq!(w.count("run").await, 0);

    let (status, body) = w.start(&task, Some("go"), start_body(2)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["replayed"], false);
    assert_eq!(body["run"]["task_id"], task);
    assert_eq!(body["run"]["task_revision"], 2);
    assert_eq!(body["run"]["source_revision"], REVISION);
    assert_eq!(body["run"]["status"], "running");
    assert_eq!(body["steps"].as_array().map(Vec::len), Some(10), "{body}");

    let (status, read) = w.get(&format!("/tasks/{task}")).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["task"]["state"], "running");
    assert_eq!(read["task"]["latest_run"]["id"], body["run"]["id"]);
    assert_eq!(read["task"]["latest_run"]["workflow_revision"], 1);

    let (budget, route, roles): (Value, Value, Value) =
        sqlx::query_as("SELECT budget, route, role_policy FROM olympus.run")
            .fetch_one(&w.db.admin)
            .await
            .expect("read the run");
    assert_eq!(
        budget,
        json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null})
    );
    assert_eq!(
        route,
        json!({"schema_version":1,"kind":"production_only","targets":["production"]})
    );
    assert_eq!(roles, json!({"schema_version":1,"roles":{}}));
}

#[tokio::test]
async fn repeated_start_same_key_replays() {
    let w = World::new().await;
    let task = w.queued("Fix login", 3).await;
    let (status, first) = w.start(&task, Some("same"), start_body(2)).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");

    let (status, again) = w.start(&task, Some("same"), start_body(2)).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["replayed"], true);
    assert_eq!(again["run"]["id"], first["run"]["id"]);
    assert_eq!(w.count("run").await, 1);
}

#[tokio::test]
async fn repeated_start_new_key_conflicts() {
    let w = World::new().await;
    let (task, run) = w.running("Fix login", "first").await;

    let response = w.start(&task, Some("second"), start_body(2)).await;
    assert_eq!(refusal(&response), (409, "run_already_active"));
    assert_eq!(response.1["error"]["run_id"], run);
    assert_eq!(w.count("run").await, 1);
}

#[tokio::test]
async fn cancel_run_route() {
    let w = World::new().await;
    let (_, run) = w.running("Claimed", "claimed").await;
    w.finish("context", StepResult::Succeeded).await;
    w.claim("analysis").await;
    let completed = |rows: Vec<Value>| -> Vec<Value> {
        rows.into_iter()
            .filter(|step| step["status"] == "succeeded")
            .collect()
    };
    let before = completed(w.rows("step", &run).await);
    assert_eq!(before.len(), 1);
    let cancel = format!("/runs/{run}/cancel");

    let (status, body) = w.post(&cancel, json!({"reason":"stop"})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(
        body,
        json!({"outcome":"requested","run_status":"cancelling"})
    );
    assert_eq!(completed(w.rows("step", &run).await), before);

    let (status, body) = w.post(&cancel, json!({"reason":"stop"})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(
        body,
        json!({"outcome":"already_requested","run_status":"cancelling"})
    );

    // Without a claimed step the run is cancelled at once, and is then terminal.
    let (_, idle) = w.running("Idle", "idle").await;
    let cancel = format!("/runs/{idle}/cancel");
    let (status, body) = w.post(&cancel, json!({"reason":"r".repeat(500)})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(
        body,
        json!({"outcome":"requested","run_status":"cancelled"})
    );
    let response = w.post(&cancel, json!({"reason":"stop"})).await;
    assert_eq!(refusal(&response), (409, "already_terminal"));
}

#[tokio::test]
async fn nul_in_cancel_reason_is_422() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "first").await;
    let before = (w.rows("step", &run).await, w.count("audit_event").await);

    let response = w
        .post(
            &format!("/runs/{run}/cancel"),
            json!({"reason":"stop\u{0}now"}),
        )
        .await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(field_names(&response.1), ["reason"]);

    let (status, read) = w.get(&format!("/runs/{run}")).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["run"]["status"], "running");
    let after = (w.rows("step", &run).await, w.count("audit_event").await);
    assert_eq!(after, before, "a refused cancel changes nothing");
}

#[tokio::test]
async fn cancel_task_route() {
    let w = World::new().await;
    let (live, run) = w.running("Live", "live").await;
    let response = w.post(&format!("/tasks/{live}/cancel"), json!({})).await;
    assert_eq!(refusal(&response), (409, "run_active"));
    assert_eq!(response.1["error"]["run_id"], run);

    let task = w.queued("Queued", 2).await;
    let cancel = format!("/tasks/{task}/cancel");
    let (status, body) = w.post(&cancel, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["state"], "cancelled");
    assert!(body["task"]["queue_position"].is_null());

    let response = w.post(&cancel, json!({})).await;
    assert_eq!(refusal(&response), (409, "task_cancelled"));
    let response = w.start(&task, Some("late"), start_body(2)).await;
    assert_eq!(refusal(&response), (409, "task_cancelled"));
}

#[tokio::test]
async fn rerun_route() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "first").await;
    w.finish("context", StepResult::Succeeded).await;
    w.finish(
        "analysis",
        StepResult::Failed {
            class: FailureClass::Permanent,
            message: "broken".into(),
        },
    )
    .await;
    let receipts = w.rows("step_receipt", &run).await;
    assert_eq!(receipts.len(), 2);
    let rerun = format!("/runs/{run}/rerun");

    let response = w.post(&rerun, json!({"node_key":"context"})).await;
    assert_eq!(refusal(&response), (409, "not_rerunnable"));

    let (status, body) = w.post(&rerun, json!({"node_key":"analysis"})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["run_id"], run);
    assert_eq!(body["iteration"], 1);
    let (step_status, iteration): (String, i32) =
        sqlx::query_as("SELECT status::text, iteration FROM olympus.step WHERE id=$1::uuid")
            .bind(body["step_id"].as_str().expect("step id"))
            .fetch_one(&w.db.admin)
            .await
            .expect("read the new step");
    assert_eq!((step_status.as_str(), iteration), ("ready", 1));

    let (status, read) = w.get(&format!("/runs/{run}")).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["run"]["status"], "running");
    assert_eq!(w.rows("step_receipt", &run).await, receipts);
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.execution_history WHERE run_id=$1::uuid AND event_name='workflow.run.rerun_started'")
        .bind(&run)
        .fetch_one(&w.db.admin)
        .await
        .expect("read the history");
    assert_eq!(events, 1);
}
