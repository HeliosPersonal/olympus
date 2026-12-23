//! AC-15 run graph route and task cost through `build_router_with_auth` (rust-core T15).

#[path = "run_graph/cost.rs"]
mod cost;
#[path = "run_graph/cost_source.rs"]
mod cost_source;
#[path = "run_graph/support.rs"]
mod support;
#[path = "run_graph/usage.rs"]
mod usage;
#[path = "run_graph/usage_support.rs"]
mod usage_support;

use axum::http::StatusCode;
use cost::{FailingCost, FixedCost, OtherCost, RUN_USD_MICROS, TASK_USD_MICROS, pull_requests};
use olympus_domain::{
    domain::actor::Actor,
    ids::MemberId,
    workflow::graph::{EdgeKind, GraphEdge, GraphNode, NodeKind, WorkflowGraph},
    workflow::step_result::StepResult,
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::workflow::revisions::publish_revision;
use olympus_testkit::new_id;
use serde_json::{Value, json};
use std::sync::Arc;
use support::{DEFAULT_KEYS, OBSERVER, OWNER, World, expected_etag, node};

fn active_keys(body: &Value) -> Vec<&str> {
    body["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .filter(|n| n["is_active"] == true)
        .filter_map(|n| n["node_key"].as_str())
        .collect()
}

fn graph_uri(project: olympus_domain::ids::ProjectId, run: &str) -> String {
    World::uri(project, &format!("/runs/{run}/graph"))
}

#[tokio::test]
async fn graph_returns_pinned_revision() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-pinned").await;
    let mut graph = WorkflowGraph::default_graph();
    graph.nodes.push(GraphNode {
        key: "extra".into(),
        kind: NodeKind::Agent,
        title: "extra".into(),
        role: Some("explorer".into()),
        config: json!({}),
    });
    graph.edges.push(GraphEdge {
        from: "deploy".into(),
        to: "extra".into(),
        kind: EdgeKind::Next,
        max_iterations: None,
    });
    publish_revision(
        &w.db.app,
        &SystemClock,
        w.main,
        "default",
        &graph,
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("publish revision 2");

    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    let keys: Vec<&str> = reply.json["graph"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .filter_map(|n| n["key"].as_str())
        .collect();
    assert_eq!(keys, DEFAULT_KEYS);
    assert_eq!(reply.json["run"]["workflow_revision"], 1);
}

#[tokio::test]
async fn graph_hides_config() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-config").await;
    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    for graph_node in reply.json["graph"]["nodes"].as_array().expect("nodes") {
        assert!(graph_node.get("config").is_none(), "{graph_node}");
    }
    let text = String::from_utf8_lossy(&reply.bytes);
    assert!(!text.contains("approval_scope"), "{text}");
}

#[tokio::test]
async fn every_running_node_is_active() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-running").await;
    w.finish("context", StepResult::Succeeded).await;
    w.finish("analysis", StepResult::Succeeded).await;
    w.claim("developer").await;
    w.claim("qa").await;
    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    assert_eq!(active_keys(&reply.json), ["developer", "qa"]);
    assert_eq!(node(&reply.json, "developer")["state"], "running");
    assert_eq!(node(&reply.json, "qa")["state"], "running");
}

#[tokio::test]
async fn rework_iterations_reported() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-rework").await;
    w.advance_to_gate().await;
    w.finish(
        "oracle_gate",
        StepResult::GateFailed {
            reason: "rework".into(),
        },
    )
    .await;
    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    let developer = node(&reply.json, "developer");
    assert_eq!(developer["iteration"], 1);
    assert_eq!(developer["rework"], json!({"max_iterations":3,"used":1}));
    assert_eq!(developer["iterations"].as_array().map(Vec::len), Some(2));
    assert_eq!(developer["attempt_count"], 1);

    w.claim("developer").await;
    let reply = w.graph(&run).await;
    assert_eq!(node(&reply.json, "developer")["attempt_count"], 2);
}

#[tokio::test]
async fn join_progress() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-join").await;
    w.finish("context", StepResult::Succeeded).await;
    w.finish("analysis", StepResult::Succeeded).await;
    w.finish("developer", StepResult::Succeeded).await;
    let qa = w.claim("qa").await;
    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    let join = node(&reply.json, "join_dev_qa");
    assert_eq!(join["join"], json!({"required":2,"succeeded":1}));
    assert_eq!(join["state"], "pending");

    w.commit(qa, StepResult::Succeeded).await;
    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    let join = node(&reply.json, "join_dev_qa");
    assert_eq!(join["join"], json!({"required":2,"succeeded":2}));
    assert_eq!(join["state"], "ready");
}

#[tokio::test]
async fn graph_etag_304() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-etag").await;
    let router = w.router(None);
    let uri = graph_uri(w.main, &run);

    let first = w.get(&router, &uri, Some(OWNER), None).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.json);
    let etag = first.etag.clone().expect("an ETag");
    assert_eq!(etag, expected_etag(&first.bytes));

    let cached = w.get(&router, &uri, Some(OWNER), Some(etag.as_str())).await;
    assert_eq!(cached.status, StatusCode::NOT_MODIFIED);
    assert_eq!(cached.etag.as_deref(), Some(etag.as_str()));
    assert!(cached.bytes.is_empty());

    w.finish("context", StepResult::Succeeded).await;
    let changed = w.get(&router, &uri, Some(OWNER), Some(etag.as_str())).await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.json);
    assert_ne!(changed.etag.as_deref(), Some(etag.as_str()));
}

#[tokio::test]
async fn graph_requires_session() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-session").await;
    let router = w.router(None);
    let uri = graph_uri(w.main, &run);
    // The same URI answers for the owner, so the 401 below is the session check, not a missing route.
    let owner = w.get(&router, &uri, Some(OWNER), None).await;
    assert_eq!(owner.status, StatusCode::OK, "{}", owner.json);
    let reply = w.get(&router, &uri, None, None).await;
    assert_eq!(reply.refusal(), (401, "unauthenticated"));
}

#[tokio::test]
async fn observer_without_grant_gets_404() {
    let w = World::new().await;
    let (_, run) = w
        .running_in(w.other, "Other work", "start-other-observer")
        .await;
    let router = w.router(None);
    let reply = w
        .get(&router, &graph_uri(w.other, &run), Some(OBSERVER), None)
        .await;
    assert_eq!(reply.refusal(), (404, "project_not_found"));
}

#[tokio::test]
async fn other_project_run_is_404() {
    let w = World::new().await;
    let (_, run_other) = w.running_in(w.other, "Other work", "start-other").await;
    let reply = w.graph(&run_other).await;
    assert_eq!(reply.refusal(), (404, "run_not_found"));
}

#[tokio::test]
async fn malformed_ids_are_404() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-malformed").await;
    let router = w.router(None);
    let by_project = w
        .get(
            &router,
            &format!("/api/v1/projects/not-a-uuid/runs/{run}/graph"),
            Some(OWNER),
            None,
        )
        .await;
    assert_eq!(by_project.refusal(), (404, "project_not_found"));
    let by_run = w
        .get(&router, &graph_uri(w.main, "not-a-uuid"), Some(OWNER), None)
        .await;
    assert_eq!(by_run.refusal(), (404, "run_not_found"));
}

#[tokio::test]
async fn cost_null_without_usage() {
    let w = World::new().await;
    let (task, run) = w.running("Fix login", "start-null-cost").await;
    let reply = w.graph(&run).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    assert_eq!(
        reply.json["cost"],
        json!({"task_usd_micros":null,"run_usd_micros":null,"pull_requests":[]})
    );
    let router = w.router(None);
    let listed = w
        .get(&router, &World::uri(w.main, "/tasks"), Some(OWNER), None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.json);
    let row = listed.json["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == task.as_str())
        .expect("the started task");
    assert_eq!(row.get("cost_usd_micros"), Some(&Value::Null));
}

#[tokio::test]
async fn cost_from_source() {
    let w = World::new().await;
    let (task, run) = w.running("Fix login", "start-cost").await;
    let next = w.queued("Next work").await;
    let router = w.router(Some(Arc::new(FixedCost)));

    let reply = w
        .get(&router, &graph_uri(w.main, &run), Some(OWNER), None)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json);
    assert_eq!(
        reply.json["cost"],
        json!({
            "task_usd_micros": TASK_USD_MICROS,
            "run_usd_micros": RUN_USD_MICROS,
            "pull_requests": pull_requests(),
        })
    );

    let listed = w
        .get(&router, &World::uri(w.main, "/tasks"), Some(OWNER), None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.json);
    for row in listed.json["tasks"].as_array().expect("tasks") {
        assert_eq!(row["cost_usd_micros"], TASK_USD_MICROS, "{row}");
    }

    let got = w
        .get(
            &router,
            &World::uri(w.main, &format!("/tasks/{task}")),
            Some(OWNER),
            None,
        )
        .await;
    assert_eq!(got.status, StatusCode::OK, "{}", got.json);
    assert_eq!(got.json["task"]["cost_usd_micros"], TASK_USD_MICROS);

    let upcoming = w
        .get(
            &router,
            &World::uri(w.main, "/tasks/next"),
            Some(OWNER),
            None,
        )
        .await;
    assert_eq!(upcoming.status, StatusCode::OK, "{}", upcoming.json);
    assert_eq!(upcoming.json["task"]["id"], next.as_str());
    assert_eq!(upcoming.json["task"]["cost_usd_micros"], TASK_USD_MICROS);
}

#[tokio::test]
async fn graph_etag_changes_with_cost() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-etag-cost").await;
    let uri = graph_uri(w.main, &run);
    let fixed = w.router(Some(Arc::new(FixedCost)));
    let other = w.router(Some(Arc::new(OtherCost)));

    let first = w.get(&fixed, &uri, Some(OWNER), None).await;
    let second = w.get(&other, &uri, Some(OWNER), None).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.json);
    assert_eq!(second.status, StatusCode::OK, "{}", second.json);
    assert_ne!(first.etag, second.etag);
}

#[tokio::test]
async fn cost_failure_is_internal_error() {
    let w = World::new().await;
    let (_, run) = w.running("Fix login", "start-cost-failure").await;
    let router = w.router(Some(Arc::new(FailingCost)));
    let graph = w
        .get(&router, &graph_uri(w.main, &run), Some(OWNER), None)
        .await;
    assert_eq!(graph.refusal(), (500, "internal_error"));
    let listed = w
        .get(&router, &World::uri(w.main, "/tasks"), Some(OWNER), None)
        .await;
    assert_eq!(listed.refusal(), (500, "internal_error"));
}
