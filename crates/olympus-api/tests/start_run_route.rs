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
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let app = build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let mut request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/projects/{project}/runs"))
        .header("host", "olympus.example.com")
        .header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture")
        .header("content-type", "application/json");
    if let Some(actor) = actor {
        let role = if matches!(actor, Actor::Owner(_)) {
            "owner"
        } else {
            "observer"
        };
        let member = if role == "owner" {
            uuid::Uuid::from_u128(1)
        } else {
            uuid::Uuid::from_u128(2)
        };
        sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role) ON CONFLICT (id) DO NOTHING")
            .bind(member).bind(member.to_string()).bind(role).execute(&db.app).await.expect("member");
        sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, decode('7a16f44e82f892c5db994ff1fe2c468656ad31af77ebe04b1d02be3bf8d4cc8e','hex'), $2, 'csrf-fixture', now(), now() + interval '1 hour') ON CONFLICT (token_hash) DO UPDATE SET member_id = EXCLUDED.member_id")
            .bind(new_id()).bind(member).execute(&db.app).await.expect("session");
        request = request.header("cookie", "olympus_session=test-session-token");
    }
    if let Some(key) = key {
        request = request.header("Idempotency-Key", key);
    }
    let response = app
        .oneshot(
            request
                .body(Body::from(body.to_string()))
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
async fn setup() -> (
    TestDb,
    olympus_domain::ids::ProjectId,
    olympus_domain::ids::TaskId,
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
    .expect("default workflow must be seeded");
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
    assert!(
        first["run"]["id"]
            .as_str()
            .expect("HTTP test fixture or response must be valid")
            .parse::<olympus_domain::ids::RunId>()
            .is_ok()
    );
    assert!(
        first["run"]["workflow_revision_id"]
            .as_str()
            .expect("HTTP test fixture or response must be valid")
            .parse::<olympus_domain::ids::WorkflowRevisionId>()
            .is_ok()
    );
    assert!(
        first["run"]["created_at"]
            .as_str()
            .expect("HTTP test fixture or response must be valid")
            .contains('T')
    );
    assert_eq!(first["run"]["task_revision"], 1);
    assert_eq!(first["run"]["source_revision"], input["source_revision"]);
    assert_eq!(
        first["run"]
            .as_object()
            .expect("HTTP test fixture or response must be valid")
            .len(),
        11
    );
    assert_eq!(first["run"]["project_id"], project.to_string());
    assert_eq!(first["run"]["task_id"], task.to_string());
    assert_eq!(first["run"]["workflow_key"], "default");
    assert_eq!(first["run"]["workflow_revision"], 1);
    assert_eq!(first["run"]["semantics_version"], 1);
    assert_eq!(first["run"]["status"], "running");
    assert_eq!(
        first["steps"]
            .as_array()
            .expect("HTTP test fixture or response must be valid")
            .len(),
        10
    );
    for (step, (key, kind)) in first["steps"]
        .as_array()
        .expect("HTTP test fixture or response must be valid")
        .iter()
        .zip([
            ("context", "agent"),
            ("analysis", "agent"),
            ("developer", "agent"),
            ("qa", "agent"),
            ("join_dev_qa", "join"),
            ("oracle_review", "agent"),
            ("oracle_gate", "gate"),
            ("ci", "operation"),
            ("approval", "human"),
            ("deploy", "operation"),
        ])
    {
        assert_eq!(
            step.as_object()
                .expect("HTTP test fixture or response must be valid")
                .len(),
            5
        );
        assert!(
            step["id"]
                .as_str()
                .expect("HTTP test fixture or response must be valid")
                .parse::<olympus_domain::ids::StepId>()
                .is_ok()
        );
        assert_eq!(step["node_key"], key);
        assert_eq!(step["node_kind"], kind);
        assert_eq!(step["iteration"], 0);
        assert_eq!(
            step["status"],
            if key == "context" { "ready" } else { "pending" }
        );
    }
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
    assert_eq!(result["error"]["code"], "unauthenticated");
    for actor in [Actor::Observer(MemberId(new_id()))] {
        let (status, result) = send(&db, project, Some(actor), None, invalid.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(result["error"]["code"], "forbidden");
    }
    for key in [None, Some("bad key")] {
        let (status, result) = send(&db, project, Some(owner()), key, body(task)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(result["error"]["code"], "invalid_request");
        assert!(result["error"]["fields"].is_array());
    }
    let missing_project = new_id();
    let mut invalid = body(new_id());
    invalid["source_revision"] = json!("bad");
    let (status, result) = send(&db, missing_project, Some(owner()), Some("key"), invalid).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(result["error"]["code"], "invalid_request");
    assert!(
        result["error"]["fields"]
            .as_array()
            .expect("HTTP test fixture or response must be valid")
            .iter()
            .any(|f| f["field"] == "source_revision")
    );
}

#[tokio::test]
async fn auth_precedes_oversized_body_rejection() {
    let (db, project, _) = setup().await;
    let oversized = json!({"padding": "x".repeat(3 * 1024 * 1024)});
    for (actor, expected_status, code) in [
        (None, StatusCode::UNAUTHORIZED, "unauthenticated"),
        (
            Some(Actor::Observer(MemberId(new_id()))),
            StatusCode::FORBIDDEN,
            "forbidden",
        ),
    ] {
        let (status, result) = send(&db, project, actor, Some("key"), oversized.clone()).await;
        assert_eq!(status, expected_status);
        assert_eq!(result["error"]["code"], code);
    }
}

#[tokio::test]
async fn post_runs_refuses_second_live_run_and_cancelled_task() {
    let (db, project, task) = setup().await;
    let (status, first) = send(&db, project, Some(owner()), Some("first"), body(task)).await;
    assert_eq!(status, StatusCode::CREATED);
    let run = &first["run"]["id"];

    let (status, result) = send(&db, project, Some(owner()), Some("second"), body(task)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{result}");
    assert_eq!(result["error"]["code"], "run_already_active");
    assert_eq!(&result["error"]["run_id"], run);

    sqlx::query("UPDATE olympus.run SET status='cancelled'")
        .execute(&db.admin)
        .await
        .expect("finish the run");
    sqlx::query("UPDATE olympus.task SET lifecycle='cancelled', cancelled_at=now()")
        .execute(&db.admin)
        .await
        .expect("cancel the task");
    let (status, result) = send(&db, project, Some(owner()), Some("third"), body(task)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{result}");
    assert_eq!(result["error"]["code"], "task_cancelled");

    let (status, replay) = send(&db, project, Some(owner()), Some("first"), body(task)).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["replayed"], true);
    assert_eq!(&replay["run"]["id"], run);
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.run")
        .fetch_one(&db.admin)
        .await
        .expect("count runs");
    assert_eq!(runs, 1);
}
