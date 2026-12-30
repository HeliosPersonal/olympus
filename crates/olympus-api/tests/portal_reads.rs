use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::{domain::actor::Actor, ids::MemberId};
use olympus_platform::clock::SystemClock;
use olympus_postgres::workflow::seed::create_project_with_default_workflow;
use olympus_testkit::{TestDb, fixtures::insert_task, new_id};
use serde_json::{Value, json};
use sqlx::Row;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

const OWNER_TOKEN: &str = "owner-session-token";
const OBSERVER_TOKEN: &str = "observer-session-token";

fn owner() -> Actor {
    Actor::Owner(MemberId(new_id()))
}

async fn send(
    db: &TestDb,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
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
        .header("x-csrf-token", "csrf-fixture")
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("cookie", format!("olympus_session={token}"));
    }
    if body.is_some() {
        request = request.header("Idempotency-Key", "portal-reads-key");
    }
    let payload = body.map(|v| v.to_string()).unwrap_or_default();
    let response = app
        .oneshot(
            request
                .body(Body::from(payload))
                .expect("request must build"),
        )
        .await
        .expect("router must respond");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body must be readable");
    (
        status,
        serde_json::from_slice(&bytes).expect("response must contain JSON"),
    )
}

async fn get(db: &TestDb, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    send(db, "GET", uri, token, None).await
}

struct World {
    db: TestDb,
    main: Uuid,
    other: Uuid,
}

async fn add_member(db: &TestDb, role: &str, token: &str, grant: Option<Uuid>) {
    let member = new_id();
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role)")
        .bind(member).bind(member.to_string()).bind(role).execute(&db.app).await.expect("member");
    sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', now(), now() + interval '1 hour')")
        .bind(new_id()).bind(token.as_bytes()).bind(member).execute(&db.app).await.expect("session");
    if let Some(project) = grant {
        sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)")
            .bind(member)
            .bind(project)
            .execute(&db.app)
            .await
            .expect("grant");
    }
}

async fn setup() -> World {
    let db = TestDb::fresh().await;
    let main =
        create_project_with_default_workflow(&db.app, &SystemClock, "beta-main", "Beta", &owner())
            .await
            .expect("default workflow must be seeded");
    let other = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "alpha-other",
        "Alpha",
        &owner(),
    )
    .await
    .expect("default workflow must be seeded");
    let main: Uuid = main.0;
    let other: Uuid = other.0;
    add_member(&db, "owner", OWNER_TOKEN, None).await;
    add_member(&db, "observer", OBSERVER_TOKEN, Some(main)).await;
    World { db, main, other }
}

async fn insert_run(
    db: &TestDb,
    project: Uuid,
    task: Uuid,
    status: &str,
    reason: Option<&str>,
    created_offset_secs: i32,
) -> Uuid {
    let workflow: Uuid = sqlx::query("SELECT id FROM olympus.workflow_revision WHERE project_id = $1 AND workflow_key = 'default'")
        .bind(project).fetch_one(&db.admin).await.expect("workflow").get("id");
    let run = new_id();
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,status_reason,created_by,created_at,updated_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{}','{}',1,$5::olympus.run_status,$6,'fixture',now() + make_interval(secs => $7), now() + make_interval(secs => $7))")
        .bind(run).bind(project).bind(task).bind(workflow).bind(status).bind(reason).bind(created_offset_secs as f64)
        .execute(&db.admin).await.expect("run");
    run
}

async fn insert_step(db: &TestDb, project: Uuid, run: Uuid, key: &str) -> Uuid {
    let step = new_id();
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,status_reason,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,'agent','blocked','rework_limit_reached',now(),now(),now())")
        .bind(step).bind(project).bind(run).bind(key).execute(&db.admin).await.expect("step");
    step
}

async fn insert_attempt(
    db: &TestDb,
    project: Uuid,
    run: Uuid,
    step: Uuid,
    no: i32,
    started_offset_secs: i32,
) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,failure_class,started_at) VALUES ($1,$2,$3,$4,$5,0,$5,'worker-1','failed','tool_error', now() + make_interval(secs => $6))")
        .bind(id).bind(project).bind(run).bind(step).bind(no).bind(started_offset_secs as f64)
        .execute(&db.admin).await.expect("attempt");
    id
}

#[tokio::test]
async fn projects_list_is_scoped() {
    let w = setup().await;
    let (status, owner_view) = get(&w.db, "/api/v1/projects", Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let slugs: Vec<&str> = owner_view["projects"]
        .as_array()
        .expect("projects array")
        .iter()
        .map(|p| p["slug"].as_str().expect("slug"))
        .collect();
    assert_eq!(
        slugs,
        ["alpha-other", "beta-main"],
        "owner sees all, ordered by slug"
    );
    let first = owner_view["projects"][0]
        .as_object()
        .expect("project object");
    assert_eq!(first.len(), 4);
    assert_eq!(first["repository"], Value::Null);
    assert_eq!(first["id"], w.other.to_string());
    assert_eq!(first["name"], "Alpha");

    let (status, observer_view) = get(&w.db, "/api/v1/projects", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let projects = observer_view["projects"]
        .as_array()
        .expect("projects array");
    assert_eq!(projects.len(), 1, "observer sees only the granted project");
    assert_eq!(projects[0]["id"], w.main.to_string());

    let (status, anonymous) = get(&w.db, "/api/v1/projects", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(anonymous["error"]["code"], "unauthenticated");
}

#[tokio::test]
async fn task_read_includes_latest_run() {
    let w = setup().await;
    let task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.main),
        "T-1",
        "Seed task",
    )
    .await;
    let other_task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.other),
        "T-9",
        "Other task",
    )
    .await;
    let task_id: Uuid = task.id.0;
    let older = insert_run(&w.db, w.main, task_id, "failed", Some("old"), -60).await;
    let latest = insert_run(
        &w.db,
        w.main,
        task_id,
        "blocked",
        Some("rework_limit_reached"),
        0,
    )
    .await;
    assert_ne!(older, latest);

    let (status, list) = get(
        &w.db,
        &format!("/api/v1/projects/{}/tasks", w.main),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tasks = list["tasks"].as_array().expect("tasks array");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["task_key"], "T-1");
    assert_eq!(tasks[0]["title"], "Seed task");
    assert_eq!(tasks[0]["revision"], 1);
    assert_eq!(tasks[0]["project_id"], w.main.to_string());
    assert!(tasks[0].get("brief").is_some());
    assert_eq!(tasks[0]["latest_run"]["id"], latest.to_string());
    assert_eq!(tasks[0]["latest_run"]["status"], "blocked");
    assert_eq!(
        tasks[0]["latest_run"]["status_reason"],
        "rework_limit_reached"
    );
    assert_eq!(tasks[0]["latest_run"]["workflow_revision"], 1);

    let (status, one) = get(
        &w.db,
        &format!("/api/v1/projects/{}/tasks/{}", w.main, task_id),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["task"]["id"], task_id.to_string());
    assert_eq!(one["task"]["latest_run"]["id"], latest.to_string());

    let fresh = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.main),
        "T-2",
        "No run yet",
    )
    .await;
    let (_, one) = get(
        &w.db,
        &format!("/api/v1/projects/{}/tasks/{}", w.main, fresh.id.0),
        Some(OWNER_TOKEN),
    )
    .await;
    assert!(one["task"]["latest_run"].is_null());

    let other_id: Uuid = other_task.id.0;
    let (status, missing) = get(
        &w.db,
        &format!("/api/v1/projects/{}/tasks/{}", w.main, other_id),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"]["code"], "task_not_found");
}

#[tokio::test]
async fn attempts_listed_in_order() {
    let w = setup().await;
    let task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.main),
        "T-1",
        "Seed task",
    )
    .await;
    let task_id: Uuid = task.id.0;
    let run = insert_run(&w.db, w.main, task_id, "running", None, 0).await;
    let step = insert_step(&w.db, w.main, run, "developer").await;
    let second = insert_attempt(&w.db, w.main, run, step, 2, 10).await;
    let first = insert_attempt(&w.db, w.main, run, step, 1, 0).await;

    let uri = format!("/api/v1/projects/{}/runs/{}/attempts", w.main, run);
    let (status, body) = get(&w.db, &uri, Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let attempts = body["attempts"].as_array().expect("attempts array");
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0]["id"], first.to_string());
    assert_eq!(attempts[1]["id"], second.to_string());
    assert_eq!(attempts[0].as_object().expect("attempt object").len(), 10);
    assert_eq!(attempts[0]["step_id"], step.to_string());
    assert_eq!(attempts[0]["node_key"], "developer");
    assert_eq!(attempts[0]["attempt_no"], 1);
    assert_eq!(attempts[0]["iteration"], 0);
    assert_eq!(attempts[0]["status"], "failed");
    assert_eq!(attempts[0]["failure_class"], "tool_error");
    assert_eq!(attempts[0]["worker_id"], "worker-1");
    assert!(
        attempts[0]["started_at"]
            .as_str()
            .expect("started_at")
            .contains('T')
    );
    assert!(attempts[0]["finished_at"].is_null());

    let wrong_project = format!("/api/v1/projects/{}/runs/{}/attempts", w.other, run);
    let (status, body) = get(&w.db, &wrong_project, Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "run_not_found");
}

#[tokio::test]
async fn run_view_has_status_reason() {
    let w = setup().await;
    let task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.main),
        "T-2",
        "Blocked seed task",
    )
    .await;
    let task_id: Uuid = task.id.0;
    let run = insert_run(
        &w.db,
        w.main,
        task_id,
        "blocked",
        Some("rework_limit_reached"),
        0,
    )
    .await;
    insert_step(&w.db, w.main, run, "developer").await;

    let (status, body) = get(
        &w.db,
        &format!("/api/v1/projects/{}/runs/{}", w.main, run),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["run"]["status"], "blocked");
    assert_eq!(body["run"]["status_reason"], "rework_limit_reached");
    assert!(
        body["run"]["updated_at"]
            .as_str()
            .expect("updated_at")
            .contains('T')
    );
    assert_eq!(body["run"]["id"], run.to_string());
    assert_eq!(body["steps"][0]["status_reason"], "rework_limit_reached");

    let task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.main),
        "T-3",
        "Running",
    )
    .await;
    let running = insert_run(&w.db, w.main, task.id.0, "running", None, 0).await;
    let (_, body) = get(
        &w.db,
        &format!("/api/v1/projects/{}/runs/{}", w.main, running),
        Some(OWNER_TOKEN),
    )
    .await;
    assert!(body["run"]["status_reason"].is_null());
}

#[tokio::test]
async fn observer_without_grant_gets_404() {
    let w = setup().await;
    let task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.other),
        "T-9",
        "Other task",
    )
    .await;
    let task_id: Uuid = task.id.0;
    let run = insert_run(&w.db, w.other, task_id, "running", None, 0).await;
    let step = insert_step(&w.db, w.other, run, "developer").await;
    insert_attempt(&w.db, w.other, run, step, 1, 0).await;

    for uri in [
        format!("/api/v1/projects/{}/tasks", w.other),
        format!("/api/v1/projects/{}/tasks/{}", w.other, task_id),
        format!("/api/v1/projects/{}/runs/{}", w.other, run),
        format!("/api/v1/projects/{}/runs/{}/attempts", w.other, run),
    ] {
        let (status, body) = get(&w.db, &uri, Some(OBSERVER_TOKEN)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(body["error"]["code"], "project_not_found", "{uri}");
    }
    let (status, _) = get(
        &w.db,
        &format!("/api/v1/projects/{}/tasks", w.other),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn observer_cannot_start_run() {
    let w = setup().await;
    let task = insert_task(
        &w.db,
        olympus_domain::ids::ProjectId(w.main),
        "T-1",
        "Seed task",
    )
    .await;
    let task_id: Uuid = task.id.0;
    let body = json!({"task_id":task_id.to_string(),"expected_task_revision":1,"source_revision":"0123456789abcdef0123456789abcdef01234567","workflow_key":"default","role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    let uri = format!("/api/v1/projects/{}/runs", w.main);
    let (status, result) = send(&w.db, "POST", &uri, Some(OBSERVER_TOKEN), Some(body)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(result["error"]["code"], "forbidden");
    let count: i64 = sqlx::query("SELECT count(*) AS n FROM olympus.run WHERE project_id = $1")
        .bind(w.main)
        .fetch_one(&w.db.admin)
        .await
        .expect("count")
        .get("n");
    assert_eq!(count, 0, "no run may exist after a denied observer write");
}

async fn assert_list_unauthenticated(w: &World, token: &str, why: &str) {
    let (status, body) = get(&w.db, "/api/v1/projects", Some(token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{why}");
    assert_eq!(body["error"]["code"], "unauthenticated", "{why}");
}

#[tokio::test]
async fn project_list_rejects_revoked_session() {
    let w = setup().await;
    let (status, _) = get(&w.db, "/api/v1/projects", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "session is valid before revocation");
    sqlx::query(
        "UPDATE olympus.session SET revoked_at = now() WHERE token_hash = sha256($1::bytea)",
    )
    .bind(OBSERVER_TOKEN.as_bytes())
    .execute(&w.db.admin)
    .await
    .expect("revoke session");
    assert_list_unauthenticated(&w, OBSERVER_TOKEN, "revoked session").await;
}

#[tokio::test]
async fn project_list_rejects_expired_session() {
    let w = setup().await;
    sqlx::query("UPDATE olympus.session SET auth_time = now() - interval '2 hours', expires_at = now() - interval '1 minute' WHERE token_hash = sha256($1::bytea)")
        .bind(OWNER_TOKEN.as_bytes())
        .execute(&w.db.admin)
        .await
        .expect("expire session");
    assert_list_unauthenticated(&w, OWNER_TOKEN, "expired session").await;
}

#[tokio::test]
async fn project_list_rejects_revoked_member() {
    let w = setup().await;
    sqlx::query("UPDATE olympus.member SET status = 'revoked' WHERE id = (SELECT member_id FROM olympus.session WHERE token_hash = sha256($1::bytea))")
        .bind(OBSERVER_TOKEN.as_bytes())
        .execute(&w.db.admin)
        .await
        .expect("revoke member");
    assert_list_unauthenticated(&w, OBSERVER_TOKEN, "inactive member").await;
}

#[tokio::test]
async fn project_list_drops_project_after_grant_revoked() {
    let w = setup().await;
    let (_, before) = get(&w.db, "/api/v1/projects", Some(OBSERVER_TOKEN)).await;
    assert_eq!(before["projects"][0]["id"], w.main.to_string());
    sqlx::query("UPDATE olympus.project_grant SET revoked_at = now() WHERE project_id = $1")
        .bind(w.main)
        .execute(&w.db.admin)
        .await
        .expect("revoke grant");
    let (status, after) = get(&w.db, "/api/v1/projects", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after["projects"].as_array().expect("projects array").len(),
        0,
        "revoked grant must hide the project"
    );
}

const UNCLAIMED_TOKEN: &str = "unclaimed-session-token";

async fn add_unclaimed_session(db: &TestDb, token: &str) {
    sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, pending_issuer, pending_subject, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), NULL, 'https://issuer.example', 'pending-subject', 'csrf-fixture', now(), now() + interval '1 hour')")
        .bind(new_id()).bind(token.as_bytes()).execute(&db.admin).await.expect("unclaimed session");
}

#[tokio::test]
async fn project_list_unclaimed_session_gets_no_membership() {
    let w = setup().await;
    add_unclaimed_session(&w.db, UNCLAIMED_TOKEN).await;
    let (status, body) = get(&w.db, "/api/v1/projects", Some(UNCLAIMED_TOKEN)).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "an unclaimed session must be forbidden, not unauthenticated: {body}"
    );
    assert_eq!(body["error"]["code"], "no_membership", "{body}");
}

#[tokio::test]
async fn owner_task_list_of_missing_project_is_not_found() {
    let w = setup().await;
    let missing = new_id();
    let (status, body) = get(
        &w.db,
        &format!("/api/v1/projects/{missing}/tasks"),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a missing project must not list as empty: {body}"
    );
    assert_eq!(body["error"]["code"], "project_not_found", "{body}");
}

#[tokio::test]
async fn owner_task_list_of_existing_empty_project_is_empty() {
    let w = setup().await;
    let (status, body) = get(
        &w.db,
        &format!("/api/v1/projects/{}/tasks", w.other),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["tasks"], json!([]));
}

#[tokio::test]
async fn project_list_without_session_is_unauthenticated() {
    let w = setup().await;
    let (status, body) = get(&w.db, "/api/v1/projects", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"]["code"], "unauthenticated", "{body}");
}
