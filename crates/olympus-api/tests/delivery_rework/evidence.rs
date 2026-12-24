//! The delivery read route (AC-10, T10): the two role branches and the verified pairs of a run,
//! read over HTTP after a run of the real delivery steps went through one rework.

use std::sync::Arc;

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::{
    ids::{ProjectId, RunId},
    workflow::{roles::Role, step_result::StepResult},
};
use olympus_platform::clock::SystemClock;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use crate::{
    flow::{blamed, gate_failed, oracle},
    support::{DEVELOPER_PATH, Delivery, QA_PATH, Run},
};

const OWNER: &str = "owner-session-token";
const OBSERVER: &str = "observer-session-token";

async fn add_member(delivery: &Delivery, role: &str, token: &str, grant: Option<ProjectId>) {
    let pool = &delivery.world.db.app;
    let member = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO member (id, issuer, subject, display_name, role) \
         VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role)",
    )
    .bind(member)
    .bind(member.to_string())
    .bind(role)
    .execute(pool)
    .await
    .expect("member");
    sqlx::query(
        "INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) \
         VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', now(), now() + interval '1 hour')",
    )
    .bind(Uuid::now_v7())
    .bind(token.as_bytes())
    .bind(member)
    .execute(pool)
    .await
    .expect("session");
    if let Some(project) = grant {
        sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)")
            .bind(member)
            .bind(project.as_uuid())
            .execute(pool)
            .await
            .expect("grant");
    }
}

/// `GET /api/v1/projects/{project}/runs/{run}/delivery`: the status, the JSON body (`null` when
/// the body is not JSON) and the body as text.
async fn read(
    delivery: &Delivery,
    project: ProjectId,
    run: RunId,
    token: Option<&str>,
) -> (StatusCode, Value, String) {
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let app = build_router_with_auth(
        AppState::new(delivery.world.db.app.clone(), Arc::new(SystemClock)),
        config,
    );
    let mut request = Request::builder()
        .uri(format!("/api/v1/projects/{project}/runs/{run}/delivery"))
        .header("host", "olympus.example.com")
        .header("origin", "https://olympus.example.com");
    if let Some(token) = token {
        request = request.header("cookie", format!("olympus_session={token}"));
    }
    let request = request.body(Body::empty()).expect("request must build");
    let response = crate::support::within(
        "the delivery read",
        tower::ServiceExt::oneshot(app, request),
    )
    .await
    .expect("router must respond");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body must be readable");
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body, text)
}

/// The branch of a role as the database holds it, with its newest head.
async fn branch(delivery: &Delivery, run: Run, role: Role) -> Value {
    let row = sqlx::query(
        "SELECT branch, base_sha FROM olympus.role_branch WHERE run_id = $1 AND role = $2",
    )
    .bind(run.id.as_uuid())
    .bind(role.as_str())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("read the branch");
    let head = delivery.heads(run, role).await.pop().expect("a head");
    json!({
        "role": role.as_str(),
        "branch": row.get::<String, _>("branch"),
        "base_sha": row.get::<String, _>("base_sha"),
        "head_sha": head
    })
}

/// The verdicts of the run as the database holds them, newest first, without their status.
async fn stored_verdicts(delivery: &Delivery, run: Run) -> Vec<Value> {
    sqlx::query(
        "SELECT id, outcome, brief_revision, developer_sha, qa_sha, composed_tree_sha, \
         evidence_artifact_id FROM olympus.verification_verdict WHERE run_id = $1 \
         ORDER BY seq DESC",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the verdicts")
    .iter()
    .map(|row| {
        json!({
            "id": row.get::<Uuid, _>("id"),
            "outcome": row.get::<String, _>("outcome"),
            "brief_revision": row.get::<i32, _>("brief_revision"),
            "developer_sha": row.get::<String, _>("developer_sha"),
            "qa_sha": row.get::<String, _>("qa_sha"),
            "composed_tree_sha": row.get::<String, _>("composed_tree_sha"),
            "evidence_artifact_id": row.get::<Uuid, _>("evidence_artifact_id")
        })
    })
    .collect()
}

#[tokio::test]
async fn delivery_route_shows_branches_and_verdicts() {
    let delivery = Delivery::new().await;
    add_member(&delivery, "owner", OWNER, None).await;
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(
            vec![blamed("logic_defect", "blocking", Some("developer"))],
            None,
        ),
    );
    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
    assert_eq!(outcome.result, gate_failed("developer"));
    let (_, outcome) = delivery.run_to(run, "developer").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
    assert_eq!(outcome.result, StepResult::GatePassed);

    let (status, body, text) = read(&delivery, delivery.project(), run.id, Some(OWNER)).await;

    assert_eq!(status, StatusCode::OK, "{text}");
    let mut verdicts = stored_verdicts(&delivery, run).await;
    assert_eq!(verdicts.len(), 2);
    assert_ne!(verdicts[0]["developer_sha"], verdicts[1]["developer_sha"]);
    assert_eq!(verdicts[0]["qa_sha"], verdicts[1]["qa_sha"]);
    verdicts[0]["status"] = json!("current");
    verdicts[0]["reasons"] = json!([]);
    verdicts[1]["status"] = json!("invalidated");
    verdicts[1]["reasons"] = json!(["developer_sha_changed"]);
    // The whole body: no field beside these, so no finding, check output or manifest.
    assert_eq!(
        body,
        json!({
            "run_id": run.id.to_string(),
            "branches": [
                branch(&delivery, run, Role::Developer).await,
                branch(&delivery, run, Role::Qa).await
            ],
            "verdicts": verdicts
        })
    );
    for hidden in [
        "secret_ref",
        "olympus-provider-main",
        ".txt",
        DEVELOPER_PATH,
        QA_PATH,
    ] {
        assert!(!text.contains(hidden), "the body holds {hidden}: {text}");
    }
}

#[tokio::test]
async fn delivery_route_shows_a_branch_without_a_head() {
    let delivery = Delivery::new().await;
    add_member(&delivery, "owner", OWNER, None).await;
    let run = delivery.start_run().await;
    // The role branch exists, and no head was recorded for it.
    delivery.worktree(run, Role::Developer).await;
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
    let (name, base_sha): (String, String) =
        sqlx::query_as("SELECT branch, base_sha FROM olympus.role_branch WHERE run_id = $1")
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("read the branch");

    let (status, body, text) = read(&delivery, delivery.project(), run.id, Some(OWNER)).await;

    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(
        body,
        json!({
            "run_id": run.id.to_string(),
            "branches": [
                {"role": "developer", "branch": name, "base_sha": base_sha, "head_sha": null}
            ],
            "verdicts": []
        })
    );
}

#[tokio::test]
async fn delivery_route_hides_other_runs() {
    let delivery = Delivery::new().await;
    let project = delivery.project();
    let (foreign_project, foreign_run) = (
        delivery.world.foreign.project_id,
        delivery.world.foreign.run_id,
    );
    add_member(&delivery, "owner", OWNER, None).await;
    add_member(&delivery, "observer", OBSERVER, Some(project)).await;
    let run = delivery.start_run().await;

    // A run without role branches, for everyone who may read it.
    let empty = json!({"run_id": run.id.to_string(), "branches": [], "verdicts": []});
    for token in [OWNER, OBSERVER] {
        let (status, body, text) = read(&delivery, project, run.id, Some(token)).await;
        assert_eq!(status, StatusCode::OK, "{token}: {text}");
        assert_eq!(body, empty, "{token}");
    }

    let unknown = RunId(Uuid::now_v7());
    for (case, at, of, token, expected, code) in [
        (
            "no session",
            project,
            run.id,
            None,
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
        ),
        (
            "a project the caller cannot read",
            foreign_project,
            foreign_run,
            Some(OBSERVER),
            StatusCode::NOT_FOUND,
            "project_not_found",
        ),
        (
            "an unknown run",
            project,
            unknown,
            Some(OWNER),
            StatusCode::NOT_FOUND,
            "run_not_found",
        ),
        (
            "a run of another project",
            project,
            foreign_run,
            Some(OWNER),
            StatusCode::NOT_FOUND,
            "run_not_found",
        ),
    ] {
        let (status, body, text) = read(&delivery, at, of, token).await;
        assert_eq!(status, expected, "{case}: {text}");
        assert_eq!(body["error"]["code"], code, "{case}: {text}");
    }
}
