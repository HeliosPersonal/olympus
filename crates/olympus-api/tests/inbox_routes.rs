//! Decision inbox HTTP routes: answers, redaction, project grants and filters.

mod inbox_support;

use axum::http::StatusCode;
use inbox_support::{
    OBSERVER_TOKEN, OWNER_TOKEN, PENDING_TOKEN, blocked_step, custom_revision, default_revision,
    get, human_step, insert_run, send, setup,
};
use olympus_testkit::new_id;
use serde_json::{Value, json};

const FIELDS: [&str; 18] = [
    "id",
    "kind",
    "project_id",
    "project_slug",
    "task_id",
    "task_key",
    "task_title",
    "run_id",
    "step_id",
    "node_key",
    "iteration",
    "approval_scope",
    "reason",
    "since",
    "deadline",
    "actions",
    "deep_link",
    "redacted",
];

fn sorted_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().expect("object").keys().cloned().collect();
    keys.sort();
    keys
}

fn item<'a>(items: &'a [Value], id: &str) -> &'a Value {
    items
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("no item {id} in {items:?}"))
}

#[tokio::test]
async fn owner_lists_and_reads_items() {
    let w = setup().await;
    let revision = default_revision(&w.db, w.main).await;
    let waiting = insert_run(&w.db, w.main, revision, "running", None).await;
    let approval = human_step(&w.db, w.main, waiting, "approval").await;
    let blocked = insert_run(
        &w.db,
        w.main,
        revision,
        "blocked",
        Some("rework_limit_reached"),
    )
    .await;
    blocked_step(&w.db, w.main, blocked).await;

    let (status, body) = get(&w.db, "/api/v1/inbox", Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 2);
    let items = body["items"].as_array().expect("items array");
    let mut expected: Vec<&str> = FIELDS.to_vec();
    expected.sort();

    let approval_item = item(items, &format!("step:{approval}"));
    assert_eq!(sorted_keys(approval_item), expected);
    assert_eq!(approval_item["kind"], "production_approval");
    assert_eq!(approval_item["redacted"], false);
    assert_eq!(approval_item["actions"], json!(["open_portal_approval"]));

    let run_item = item(items, &format!("run:{blocked}"));
    assert_eq!(sorted_keys(run_item), expected);
    assert_eq!(run_item["kind"], "blocked_run");
    assert_eq!(run_item["redacted"], false);
    assert_eq!(run_item["actions"], json!(["rerun_step", "cancel_run"]));

    let (status, one) = get(
        &w.db,
        &format!("/api/v1/inbox/step:{approval}"),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["item"], *approval_item);
}

#[tokio::test]
async fn production_and_rollback_items_offer_portal_only() {
    let w = setup().await;
    let revision = default_revision(&w.db, w.main).await;
    let production_run = insert_run(&w.db, w.main, revision, "running", None).await;
    human_step(&w.db, w.main, production_run, "approval").await;
    let custom = custom_revision(&w.db, w.main).await;
    let rollback_run = insert_run(&w.db, w.main, custom, "running", None).await;
    human_step(&w.db, w.main, rollback_run, "back").await;

    let (status, body) = get(&w.db, "/api/v1/inbox", Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    for kind in ["production_approval", "rollback_approval"] {
        let found = items
            .iter()
            .find(|item| item["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} item in {items:?}"));
        assert_eq!(found["actions"], json!(["open_portal_approval"]), "{kind}");
    }
}

#[tokio::test]
async fn observer_gets_redacted_items() {
    let w = setup().await;
    let revision = default_revision(&w.db, w.main).await;
    let waiting = insert_run(&w.db, w.main, revision, "running", None).await;
    let approval = human_step(&w.db, w.main, waiting, "approval").await;
    let blocked = insert_run(
        &w.db,
        w.main,
        revision,
        "blocked",
        Some("rework_limit_reached"),
    )
    .await;
    blocked_step(&w.db, w.main, blocked).await;

    let (status, body) = get(&w.db, "/api/v1/inbox", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 2);
    let items = body["items"].as_array().expect("items array");
    assert!(!body.to_string().contains("rework_limit_reached"));
    for listed in items {
        assert_redacted(listed);
    }

    let (status, one) = get(
        &w.db,
        &format!("/api/v1/inbox/step:{approval}"),
        Some(OBSERVER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_redacted(&one["item"]);
}

fn assert_redacted(item: &Value) {
    assert_eq!(item["redacted"], true);
    for field in [
        "task_title",
        "reason",
        "step_id",
        "node_key",
        "iteration",
        "approval_scope",
        "deadline",
    ] {
        assert!(item[field].is_null(), "{field} must be redacted: {item}");
    }
    assert_eq!(item["actions"], json!([]));
    assert!(!item["task_key"].is_null(), "task_key stays visible");
    let id = item["id"].as_str().expect("id");
    assert_eq!(item["deep_link"], format!("/#inbox/{id}"));
}

#[tokio::test]
async fn observer_never_sees_other_project_items() {
    let w = setup().await;
    let other_revision = default_revision(&w.db, w.other).await;
    let other_run = insert_run(&w.db, w.other, other_revision, "running", None).await;
    let other_step = human_step(&w.db, w.other, other_run, "approval").await;
    let main_revision = default_revision(&w.db, w.main).await;
    let main_run = insert_run(
        &w.db,
        w.main,
        main_revision,
        "blocked",
        Some("paused_by_owner"),
    )
    .await;

    let (status, body) = get(&w.db, "/api/v1/inbox", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    let text = body.to_string();
    assert!(
        text.contains(&main_run.to_string()),
        "granted item is listed"
    );
    assert!(
        !text.contains(&other_step.to_string()),
        "other project step leaks"
    );
    assert!(
        !text.contains(&other_run.to_string()),
        "other project run leaks"
    );
}

#[tokio::test]
async fn observer_filter_on_ungranted_project_is_404() {
    let w = setup().await;
    let uri = format!("/api/v1/inbox?project_id={}", w.other);
    let (status, body) = get(&w.db, &uri, Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "project_not_found");
}

#[tokio::test]
async fn get_item_outside_grants_is_404() {
    let w = setup().await;
    let revision = default_revision(&w.db, w.other).await;
    let run = insert_run(&w.db, w.other, revision, "running", None).await;
    let step = human_step(&w.db, w.other, run, "approval").await;

    let uri = format!("/api/v1/inbox/step:{step}");
    let (status, body) = get(&w.db, &uri, Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "item_not_found");

    let absent = format!("/api/v1/inbox/run:{}", new_id());
    let (status, body) = get(&w.db, &absent, Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "item_not_found");
}

#[tokio::test]
async fn malformed_item_id_is_404() {
    let w = setup().await;
    let uuid = new_id();
    for id in [
        "bogus".to_string(),
        "step:not-a-uuid".to_string(),
        "run:".to_string(),
        format!("task:{uuid}"),
    ] {
        let uri = format!("/api/v1/inbox/{id}");
        let (status, body) = get(&w.db, &uri, Some(OWNER_TOKEN)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}");
        assert_eq!(body["error"]["code"], "item_not_found", "{id}");
    }
}

#[tokio::test]
async fn inbox_requires_member_session() {
    let w = setup().await;
    let item_uri = format!("/api/v1/inbox/step:{}", new_id());
    for uri in ["/api/v1/inbox", item_uri.as_str()] {
        let (status, body) = send(&w.db, uri, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "no cookie: {uri}");
        assert_eq!(body["error"]["code"], "unauthenticated", "{uri}");

        let (status, body) = send(&w.db, uri, None, Some("Bearer v1.x")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "bearer only: {uri}");
        assert_eq!(body["error"]["code"], "unauthenticated", "{uri}");

        let (status, body) = send(&w.db, uri, Some(PENDING_TOKEN), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "pending session: {uri}");
        assert_eq!(body["error"]["code"], "no_membership", "{uri}");
    }
}

#[tokio::test]
async fn invalid_query_is_422() {
    let w = setup().await;
    for (query, field) in [
        ("kind=nope", "kind"),
        ("kind=", "kind"),
        ("project_id=x", "project_id"),
        ("limit=0", "limit"),
        ("limit=201", "limit"),
        ("limit=a", "limit"),
    ] {
        let uri = format!("/api/v1/inbox?{query}");
        let (status, body) = get(&w.db, &uri, Some(OWNER_TOKEN)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
        assert_eq!(body["error"]["code"], "invalid_request", "{query}");
        assert_eq!(body["error"]["message"], "invalid request", "{query}");
        assert_eq!(body["error"]["fields"][0]["field"], field, "{query}");
    }
    let (_, body) = get(&w.db, "/api/v1/inbox?kind=nope", Some(OWNER_TOKEN)).await;
    assert_eq!(
        body["error"]["fields"],
        json!([{"field": "kind", "reason": "invalid value"}])
    );
}

#[tokio::test]
async fn kind_csv_and_limit_are_applied() {
    let w = setup().await;
    let revision = default_revision(&w.db, w.main).await;
    let waiting = insert_run(&w.db, w.main, revision, "running", None).await;
    human_step(&w.db, w.main, waiting, "approval").await;
    insert_run(&w.db, w.main, revision, "blocked", Some("quota_exhausted")).await;
    let blocked = insert_run(
        &w.db,
        w.main,
        revision,
        "blocked",
        Some("rework_limit_reached"),
    )
    .await;
    blocked_step(&w.db, w.main, blocked).await;

    let uri = "/api/v1/inbox?kind=production_approval,quota_parked&limit=1";
    let (status, body) = get(&w.db, uri, Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 2);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert!(
        ["production_approval", "quota_parked"].contains(&items[0]["kind"].as_str().unwrap_or("")),
        "{items:?}"
    );

    let unknown = format!("/api/v1/inbox?project_id={}", new_id());
    let (status, body) = get(&w.db, &unknown, Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 0);
    assert_eq!(body["items"], json!([]));
}
