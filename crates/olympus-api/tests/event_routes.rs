//! `GET /api/v1/projects/{id}/events`.

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::workflow::seed::create_project_with_default_workflow;
use olympus_testkit::{TestDb, fixtures::insert_task, new_id};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

const OWNER_TOKEN: &str = "owner-session-token";
const OBSERVER_TOKEN: &str = "observer-session-token";

async fn get(db: &TestDb, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let app = build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let mut request = Request::builder()
        .method("GET")
        .uri(uri)
        .header("host", "olympus.example.com");
    if let Some(token) = token {
        request = request.header("cookie", format!("olympus_session={token}"));
    }
    let response = app
        .oneshot(request.body(Body::empty()).expect("request"))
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

/// A project with one task, one run and one agent step.
struct Seeded {
    project: Uuid,
    task: Uuid,
    run: Uuid,
    step: Uuid,
}

async fn seed_project(db: &TestDb, slug: &str) -> Seeded {
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        slug,
        slug,
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("default workflow")
    .0;
    let task = insert_task(db, ProjectId(project), "T-1", "Seed task")
        .await
        .id
        .as_uuid();
    let (run, step) = (new_id(), new_id());
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) SELECT $1,$2,$3,1,'{}',id,repeat('a',40),'{}','{}','{}',1,'running','fixture',now(),now() FROM olympus.workflow_revision WHERE project_id=$2 AND workflow_key='default'")
        .bind(run).bind(project).bind(task).execute(&db.admin).await.expect("run");
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,available_at,created_at,updated_at) VALUES ($1,$2,$3,'development','agent','ready',now(),now(),now())")
        .bind(step).bind(project).bind(run).execute(&db.admin).await.expect("step");
    Seeded {
        project,
        task,
        run,
        step,
    }
}

async fn setup() -> (TestDb, Seeded, Seeded) {
    let db = TestDb::fresh().await;
    let main = seed_project(&db, "beta-main").await;
    let other = seed_project(&db, "alpha-other").await;
    add_member(&db, "owner", OWNER_TOKEN, None).await;
    add_member(&db, "observer", OBSERVER_TOKEN, Some(main.project)).await;
    (db, main, other)
}

async fn history(db: &TestDb, seeded: &Seeded, name: &str, at: &str) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,1,'ready','claimed','orchestrator:w1','{\"note\":\"sentinel-payload\"}',$6::timestamptz)")
        .bind(id).bind(seeded.project).bind(seeded.run).bind(seeded.step).bind(name).bind(at)
        .execute(&db.admin).await.expect("history");
    id
}

async fn audit(db: &TestDb, project: Option<Uuid>, payload: Value, at: &str) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.audit_event (id,project_id,actor,event_name,schema_version,payload,occurred_at) VALUES ($1,$2,'system','task.lifecycle.changed',1,$3,$4::timestamptz)")
        .bind(id).bind(project).bind(payload).bind(at)
        .execute(&db.admin).await.expect("audit");
    id
}

/// The seeded projects carry their own events; only those after this instant are asserted.
const FUTURE: &str = "2099-01-01T00:00:0";

fn uri(project: Uuid, query: &str) -> String {
    format!("/api/v1/projects/{project}/events{query}")
}

fn ids(body: &Value) -> Vec<String> {
    body["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|e| e["id"].as_str().expect("id").to_owned())
        .collect()
}

#[tokio::test]
async fn both_logs_are_listed_newest_first_without_payloads() {
    let (db, main, other) = setup().await;
    let step = history(&db, &main, "workflow.step.claimed", &format!("{FUTURE}1Z")).await;
    let change = audit(
        &db,
        Some(main.project),
        json!({"task_id": main.task, "note": "sentinel-payload"}),
        &format!("{FUTURE}2Z"),
    )
    .await;
    let foreign = audit(
        &db,
        Some(main.project),
        json!({"task_id": other.task}),
        &format!("{FUTURE}3Z"),
    )
    .await;
    history(&db, &other, "workflow.step.claimed", &format!("{FUTURE}4Z")).await;
    audit(&db, None, json!({}), &format!("{FUTURE}5Z")).await;
    let (status, body) = get(&db, &uri(main.project, "?limit=3"), Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), [foreign, change, step].map(|id| id.to_string()));
    // Another project's task is never named.
    assert_eq!(body["events"][0]["task_id"], Value::Null);
    assert_eq!(body["events"][1]["task_id"], main.task.to_string());
    let claimed = &body["events"][2];
    assert_eq!(claimed["label"], "workflow.step.claimed");
    assert_eq!(claimed["actor"], "orchestrator:w1");
    assert_eq!(claimed["task_id"], main.task.to_string());
    assert_eq!(claimed["node_key"], "development");
    assert_eq!(claimed["from"], "ready");
    assert_eq!(claimed["to"], "claimed");
    assert!(claimed["time"].is_string());
    let mut keys: Vec<&String> = claimed.as_object().expect("event").keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "actor", "from", "id", "label", "node_key", "task_id", "time", "to"
        ]
    );
    assert!(!body.to_string().contains("sentinel-payload"));
}

#[tokio::test]
async fn older_pages_lose_no_event_that_shares_a_time() {
    let (db, main, _) = setup().await;
    let oldest = history(&db, &main, "workflow.step.claimed", &format!("{FUTURE}1Z")).await;
    let first = history(&db, &main, "workflow.run.resumed", &format!("{FUTURE}2Z")).await;
    let second = history(&db, &main, "workflow.run.cancelled", &format!("{FUTURE}2Z")).await;
    let newest = history(&db, &main, "workflow.run.succeeded", &format!("{FUTURE}3Z")).await;
    let (_, page) = get(&db, &uri(main.project, "?limit=2"), Some(OWNER_TOKEN)).await;
    assert_eq!(ids(&page), [newest, second, first].map(|id| id.to_string()));
    let before = page["next_before"]
        .as_str()
        .expect("cursor")
        .replace('+', "%2B");
    let (status, older) = get(
        &db,
        &uri(main.project, &format!("?limit=1&before={before}")),
        Some(OWNER_TOKEN),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{older}");
    assert_eq!(ids(&older), [oldest.to_string()]);
    let (_, all) = get(&db, &uri(main.project, "?limit=100"), Some(OWNER_TOKEN)).await;
    assert_eq!(all["next_before"], Value::Null);
}

#[tokio::test]
async fn bad_values_and_foreign_projects_are_refused() {
    let (db, main, other) = setup().await;
    for query in ["?limit=0", "?limit=101", "?limit=x", "?before=yesterday"] {
        let (status, _) = get(&db, &uri(main.project, query), Some(OWNER_TOKEN)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}");
    }
    for (project, token) in [(other.project, OBSERVER_TOKEN), (new_id(), OWNER_TOKEN)] {
        let (status, body) = get(&db, &uri(project, ""), Some(token)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "project_not_found");
    }
}
