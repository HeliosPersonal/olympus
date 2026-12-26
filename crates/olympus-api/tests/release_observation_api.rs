//! constant-learning-poc T8, AC-08: the observation read route for owners and granted observers.
// reason: test code may read the wall clock, because session tokens carry wall-clock times
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::Engine;
use chrono::{Duration, SubsecRound, Utc};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::release::approval::{ReleaseApproval, ReportRequest};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
};
use olympus_postgres::release::PgReleaseApproval;
use olympus_testkit::{
    ManualClock, TestDb, new_id,
    release::{
        advance_to_approval, approve_release, candidate_subject, claim_request, deploy_caller,
        release_digest, release_project, report_request, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

const OWNER: &str = "owner-session-token";
const OBSERVER: &str = "observer-session-token";
const STRANGER: &str = "stranger-session-token";
const CSRF: &str = "csrf-fixture";
const ORIGIN: &str = "https://olympus.example.com";
const CHANNEL_KEY: [u8; 32] = [7; 32];

/// The state of one fixture: a router, two projects and their runs.
struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    router: Router,
    project: ProjectId,
    other: ProjectId,
    run: RunId,
}

fn digest() -> String {
    release_digest('1')
}

async fn world() -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    let other = release_project(&db, &clock, "other-project").await;
    seed_release_target(&db, other).await;
    let run = start_release_run(&db, &clock, project, "OBS-API").await;
    advance_to_approval(&db, &clock, run).await;
    let channel_key = base64::engine::general_purpose::STANDARD.encode(CHANNEL_KEY);
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some(ORIGIN.into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        "OLYMPUS_GITHUB_OIDC_ISSUER" => Some("https://issuer.example".into()),
        "OLYMPUS_GITHUB_OIDC_AUDIENCE" => Some("olympus".into()),
        "OLYMPUS_GITHUB_OIDC_JWKS_URL" => Some("https://issuer.example/jwks".into()),
        "OLYMPUS_OWNER_CHANNEL_KEY" => Some(channel_key.clone()),
        _ => None,
    })
    .expect("configuration");
    let router = build_router_with_auth(AppState::new(db.app.clone(), clock.clone()), config);
    let world = World {
        db,
        clock,
        router,
        project,
        other,
        run,
    };
    world.member("owner", OWNER, None).await;
    world.member("observer", OBSERVER, Some(project)).await;
    world.member("observer", STRANGER, None).await;
    world
}

impl World {
    /// A member with a session authenticated at the present instant of the clock.
    async fn member(&self, role: &str, token: &str, grant: Option<ProjectId>) {
        let member = new_id();
        sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::olympus.member_role)")
            .bind(member)
            .bind(member.to_string())
            .bind(role)
            .execute(&self.db.app)
            .await
            .expect("member");
        sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, $4, $5, $6)")
            .bind(new_id())
            .bind(token.as_bytes())
            .bind(member)
            .bind(CSRF)
            .bind(self.clock.now())
            .bind(self.clock.now() + Duration::days(1))
            .execute(&self.db.app)
            .await
            .expect("session");
        if let Some(project) = grant {
            sqlx::query(
                "INSERT INTO olympus.project_grant (member_id, project_id) VALUES ($1, $2)",
            )
            .bind(member)
            .bind(project.as_uuid())
            .execute(&self.db.app)
            .await
            .expect("grant");
        }
    }

    /// A GET of the route with a session cookie.
    async fn get(&self, uri: &str, session: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri(uri)
            .header("host", "olympus.example.com")
            .header("cookie", format!("olympus_session={session}"))
            .body(Body::empty())
            .expect("request");
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("router must respond");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn uri(&self, project: ProjectId, run: RunId) -> String {
        format!("/api/v1/projects/{project}/runs/{run}/observation")
    }

    /// Qualifies the run, approves it, claims the deploy and reports a confirmed rollout now.
    async fn deploy_confirmed(&self) {
        seed_qualified_candidate(
            &self.db.app,
            &self.db.admin,
            self.clock.clone(),
            self.project,
            self.run,
            &digest(),
        )
        .await;
        let subject =
            candidate_subject(&self.db.app, self.clock.clone(), self.project, self.run).await;
        approve_release(
            &self.db.app,
            &self.clock,
            self.project,
            self.run,
            subject.clone(),
        )
        .await
        .expect("approve");
        let approval: Uuid = sqlx::query_scalar(
            "SELECT approval_id FROM olympus.release_approval WHERE run_id = $1",
        )
        .bind(self.run.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("the approval");
        let port = PgReleaseApproval::new(self.db.app.clone(), self.clock.clone());
        let claimed = port
            .claim(
                &deploy_caller(self.project),
                claim_request(approval, &subject, "800"),
            )
            .await
            .expect("claim");
        let report: ReportRequest =
            report_request(&claimed.operation_key, "800", &digest(), self.clock.now());
        port.report(&deploy_caller(self.project), report)
            .await
            .expect("report");
    }
}

#[tokio::test]
async fn no_observation_is_null() {
    let world = world().await;
    let (status, body) = world.get(&world.uri(world.project, world.run), OWNER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"observation": null}));
}

#[tokio::test]
async fn route_returns_the_view() {
    let world = world().await;
    world.deploy_confirmed().await;
    let (status, body) = world.get(&world.uri(world.project, world.run), OWNER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let view = &body["observation"];
    assert_eq!(view["status"], "observing", "{body}");
    assert_eq!(view["generation"], 7, "{body}");
    assert_eq!(view["image_digest"], digest(), "{body}");
    assert!(view["id"].is_string(), "{body}");
    assert!(view["ends_at"].is_string(), "{body}");
    assert_eq!(view["samples"]["generation"], 0, "{body}");
    assert_eq!(view["finding_id"], Value::Null, "{body}");
    assert_eq!(view["incident_task_id"], Value::Null, "{body}");
}

#[tokio::test]
async fn observer_with_grant_reads() {
    let world = world().await;
    world.deploy_confirmed().await;
    let (status, body) = world
        .get(&world.uri(world.project, world.run), OBSERVER)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["observation"]["status"], "observing", "{body}");
}

#[tokio::test]
async fn observer_without_grant_is_404() {
    let world = world().await;
    world.deploy_confirmed().await;
    let (status, body) = world
        .get(&world.uri(world.project, world.run), STRANGER)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "project_not_found", "{body}");
}

#[tokio::test]
async fn run_of_other_project_is_404() {
    let world = world().await;
    world.deploy_confirmed().await;
    let (status, body) = world.get(&world.uri(world.other, world.run), OWNER).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "run_not_found", "{body}");
}
