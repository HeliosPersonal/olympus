//! `GET /api/v1/projects/{id}/usage`.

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

/// An attempt that ended `hours_ago`; `tokens` is `None` when nothing was reported.
async fn attempt(
    db: &TestDb,
    seeded: &Seeded,
    number: i32,
    hours_ago: i32,
    tokens: Option<(i64, i64)>,
) -> Uuid {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at,finished_at) VALUES ($1,$2,$3,$4,$5,0,$5,'worker-1','succeeded', now() - make_interval(hours => $6, secs => 60), now() - make_interval(hours => $6))")
        .bind(id).bind(seeded.project).bind(seeded.run).bind(seeded.step).bind(number).bind(hours_ago)
        .execute(&db.admin).await.expect("attempt");
    if let Some((input, output)) = tokens {
        sqlx::query("INSERT INTO olympus.attempt_usage (attempt_id,project_id,run_id,role,billing_mode,model,turn_count,complete,input_tokens,output_tokens,recorded_at) VALUES ($1,$2,$3,'developer','api_key','model-a',1,false,$4,$5,now())")
            .bind(id).bind(seeded.project).bind(seeded.run).bind(input).bind(output)
            .execute(&db.admin).await.expect("usage");
    }
    id
}

fn uri(project: Uuid, query: &str) -> String {
    format!("/api/v1/projects/{project}/usage{query}")
}

fn ids(body: &Value) -> Vec<String> {
    body["attempts"]
        .as_array()
        .expect("attempts")
        .iter()
        .map(|a| a["attempt_id"].as_str().expect("id").to_owned())
        .collect()
}

#[tokio::test]
async fn attempts_are_newest_first_and_the_period_filters_them() {
    let (db, main, _) = setup().await;
    let old = attempt(&db, &main, 1, 24 * 30, Some((1, 2))).await;
    let week = attempt(&db, &main, 2, 48, Some((3, 4))).await;
    let day = attempt(&db, &main, 3, 1, Some((5, 6))).await;
    let expected = |list: &[Uuid]| list.iter().map(Uuid::to_string).collect::<Vec<_>>();
    for (query, want) in [
        ("?days=1", vec![day]),
        ("?days=7", vec![day, week]),
        ("", vec![day, week]),
        ("?days=0", vec![day, week, old]),
    ] {
        let (status, body) = get(&db, &uri(main.project, query), Some(OWNER_TOKEN)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(ids(&body), expected(&want), "{query}");
        assert_eq!(body["truncated"], false);
    }
    let (status, _) = get(&db, &uri(main.project, "?days=3"), Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn unreported_tokens_and_prices_stay_null() {
    let (db, main, _) = setup().await;
    let silent = attempt(&db, &main, 1, 2, None).await;
    let reported = attempt(&db, &main, 2, 1, Some((10, 20))).await;
    let (_, body) = get(&db, &uri(main.project, ""), Some(OWNER_TOKEN)).await;
    let first = &body["attempts"][0];
    assert_eq!(first["attempt_id"], reported.to_string());
    assert_eq!(first["run_id"], main.run.to_string());
    assert_eq!(first["task_id"], main.task.to_string());
    assert_eq!(first["node_key"], "development");
    assert_eq!(first["role"], "developer");
    assert_eq!(first["model"], "model-a");
    assert_eq!(first["attempt_no"], 2);
    assert_eq!(first["input_tokens"], 10);
    assert_eq!(first["output_tokens"], 20);
    assert_eq!(first["estimate_usd_micros"], Value::Null);
    assert!(first["started_at"].is_string() && first["finished_at"].is_string());
    let second = &body["attempts"][1];
    assert_eq!(second["attempt_id"], silent.to_string());
    for field in [
        "role",
        "model",
        "input_tokens",
        "output_tokens",
        "estimate_usd_micros",
    ] {
        assert_eq!(second[field], Value::Null, "{field}");
    }
}

#[tokio::test]
async fn an_observer_reads_only_granted_projects() {
    let (db, main, other) = setup().await;
    let own = attempt(&db, &main, 1, 1, Some((1, 1))).await;
    attempt(&db, &other, 1, 1, Some((9, 9))).await;
    let (status, body) = get(&db, &uri(main.project, ""), Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), vec![own.to_string()]);
    for (project, token) in [(other.project, OBSERVER_TOKEN), (new_id(), OWNER_TOKEN)] {
        let (status, body) = get(&db, &uri(project, ""), Some(token)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "project_not_found");
    }
    let (status, _) = get(&db, &uri(main.project, ""), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
