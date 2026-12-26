//! Fixtures for the decision inbox HTTP cases: sessions, projects, runs and steps.

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::{domain::actor::Actor, ids::MemberId, ids::ProjectId};
use olympus_platform::clock::SystemClock;
use olympus_postgres::workflow::seed::create_project_with_default_workflow;
use olympus_testkit::{TestDb, fixtures::insert_task, new_id};
use serde_json::{Value, json};
use sqlx::Row;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

pub const OWNER_TOKEN: &str = "owner-session-token";
pub const OBSERVER_TOKEN: &str = "observer-session-token";
pub const PENDING_TOKEN: &str = "pending-session-token";

/// One GET through the router. The cookie and the authorization header are sent only when given.
pub async fn send(
    db: &TestDb,
    uri: &str,
    token: Option<&str>,
    authorization: Option<&str>,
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
        .method("GET")
        .uri(uri)
        .header("host", "olympus.example.com");
    if let Some(token) = token {
        request = request.header("cookie", format!("olympus_session={token}"));
    }
    if let Some(value) = authorization {
        request = request.header("authorization", value);
    }
    let response = app
        .oneshot(request.body(Body::empty()).expect("request must build"))
        .await
        .expect("router must respond");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body must be readable");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub async fn get(db: &TestDb, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    send(db, uri, token, None).await
}

pub struct World {
    pub db: TestDb,
    pub main: Uuid,
    pub other: Uuid,
}

fn owner() -> Actor {
    Actor::Owner(MemberId::from_uuid(new_id()))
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

/// A session that has no member yet: `member_id` is NULL and the issuer and subject are pending.
async fn add_pending_session(db: &TestDb, token: &str) {
    sqlx::query("INSERT INTO session (id, token_hash, pending_issuer, pending_subject, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), 'https://issuer.example', $3, 'csrf-fixture', now(), now() + interval '1 hour')")
        .bind(new_id()).bind(token.as_bytes()).bind(new_id().to_string()).execute(&db.app).await.expect("pending session");
}

/// Projects `beta-main` (observer granted) and `alpha-other` (not granted), sessions for owner,
/// observer and a pending session.
pub async fn setup() -> World {
    let db = TestDb::fresh().await;
    let main =
        create_project_with_default_workflow(&db.app, &SystemClock, "beta-main", "Beta", &owner())
            .await
            .expect("default workflow must be seeded")
            .as_uuid();
    let other = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "alpha-other",
        "Alpha",
        &owner(),
    )
    .await
    .expect("default workflow must be seeded")
    .as_uuid();
    add_member(&db, "owner", OWNER_TOKEN, None).await;
    add_member(&db, "observer", OBSERVER_TOKEN, Some(main)).await;
    add_pending_session(&db, PENDING_TOKEN).await;
    World { db, main, other }
}

pub async fn default_revision(db: &TestDb, project: Uuid) -> Uuid {
    sqlx::query("SELECT id FROM olympus.workflow_revision WHERE project_id = $1 AND workflow_key = 'default'")
        .bind(project)
        .fetch_one(&db.admin)
        .await
        .expect("default workflow revision")
        .get("id")
}

/// Two human nodes: `ask` without a scope and `back` with the rollback scope.
pub async fn custom_revision(db: &TestDb, project: Uuid) -> Uuid {
    let graph = json!({"schema_version":1,"nodes":[
        {"key":"ask","kind":"human","title":"Clarify scope","role":null,"config":{}},
        {"key":"back","kind":"human","title":"Roll back","role":null,"config":{"approval_scope":"rollback"}}
    ],"edges":[]});
    let id = new_id();
    sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'inbox_fixture',1,1,$3,decode(repeat('00',32),'hex'),'fixture',now())")
        .bind(id).bind(project).bind(graph).execute(&db.admin).await.expect("custom revision");
    id
}

/// A run with its own task. The task key is unique per call because it takes the whole run id.
pub async fn insert_run(
    db: &TestDb,
    project: Uuid,
    revision: Uuid,
    status: &str,
    reason: Option<&str>,
) -> Uuid {
    let key = format!("T-{}", new_id().simple());
    let task = insert_task(db, ProjectId::from_uuid(project), &key, "Task").await;
    let run = new_id();
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,status_reason,created_by,created_at,updated_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{}','{}',1,$5::olympus.run_status,$6,'fixture',now(),now())")
        .bind(run).bind(project).bind(task.id.as_uuid()).bind(revision).bind(status).bind(reason)
        .execute(&db.admin).await.expect("run");
    run
}

/// A human node waiting since now.
pub async fn human_step(db: &TestDb, project: Uuid, run: Uuid, node: &str) -> Uuid {
    let step = new_id();
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,wait_started_at,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,'human','waiting',now(),now(),now(),now())")
        .bind(step).bind(project).bind(run).bind(node).execute(&db.admin).await.expect("human step");
    step
}

/// The `developer` agent node, blocked by the rework limit.
pub async fn blocked_step(db: &TestDb, project: Uuid, run: Uuid) -> Uuid {
    let step = new_id();
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,status_reason,available_at,created_at,updated_at) VALUES ($1,$2,$3,'developer','agent','blocked','rework_limit_reached',now(),now(),now())")
        .bind(step).bind(project).bind(run).execute(&db.admin).await.expect("blocked step");
    step
}
