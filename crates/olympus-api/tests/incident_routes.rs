//! `GET /api/v1/projects/{id}/incidents`: the incidents recorded by release observation.
// reason: test code may read the wall clock, because session tokens carry wall-clock times
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use chrono::{Duration, SubsecRound, Utc};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::release::{
    approval::{ClaimRequest, ReleaseApproval},
    observe::{RawSample, ReleaseObservations, SampleKind},
};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
};
use olympus_postgres::release::{PgReleaseApproval, observe::PgReleaseObservations};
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

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    router: Router,
    project: ProjectId,
    other: ProjectId,
}

async fn world() -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    let other = release_project(&db, &clock, "other-project").await;
    seed_release_target(&db, other).await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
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
    };
    world.member("owner", OWNER, None).await;
    world.member("observer", OBSERVER, Some(project)).await;
    world.member("observer", STRANGER, None).await;
    world
}

impl World {
    async fn member(&self, role: &str, token: &str, grant: Option<ProjectId>) {
        let member = new_id();
        sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::olympus.member_role)")
            .bind(member).bind(member.to_string()).bind(role)
            .execute(&self.db.app).await.expect("member");
        sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', $4, $5)")
            .bind(new_id()).bind(token.as_bytes()).bind(member)
            .bind(self.clock.now()).bind(self.clock.now() + Duration::days(1))
            .execute(&self.db.app).await.expect("session");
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

    async fn get(&self, project: impl std::fmt::Display, session: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri(format!("/api/v1/projects/{project}/incidents"))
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

    /// A run that waits at its approval. The fixture drives one live run at a time, so prepare
    /// every run before deploying any.
    async fn prepare(&self, key: &str) -> RunId {
        let run = start_release_run(&self.db, &self.clock, self.project, key).await;
        advance_to_approval(&self.db, &self.clock, run).await;
        run
    }

    /// Deploys the run with the digest and records a restart regression for it.
    async fn regression(&self, run: RunId, digit: char, workflow_run: &str) {
        let digest = release_digest(digit);
        seed_qualified_candidate(
            &self.db.app,
            &self.db.admin,
            self.clock.clone(),
            self.project,
            run,
            &digest,
        )
        .await;
        let subject = candidate_subject(&self.db.app, self.clock.clone(), self.project, run).await;
        approve_release(
            &self.db.app,
            &self.clock,
            self.project,
            run,
            subject.clone(),
        )
        .await
        .expect("approve");
        let approval: Uuid = sqlx::query_scalar(
            "SELECT approval_id FROM olympus.release_approval WHERE run_id = $1",
        )
        .bind(run.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("approval");
        let live: Option<String> = sqlx::query_scalar(
            "SELECT base_digest FROM olympus.release_target WHERE project_id = $1",
        )
        .bind(self.project.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .expect("target");
        let port = PgReleaseApproval::new(self.db.app.clone(), self.clock.clone());
        let request = ClaimRequest {
            live_digest: live,
            ..claim_request(approval, &subject, workflow_run)
        };
        let claimed = port
            .claim(&deploy_caller(self.project), request)
            .await
            .expect("claim");
        let start = self.clock.now();
        port.report(
            &deploy_caller(self.project),
            report_request(&claimed.operation_key, workflow_run, &digest, start),
        )
        .await
        .expect("report");
        let observations = PgReleaseObservations::new(self.db.app.clone(), self.clock.clone());
        let id: Uuid =
            sqlx::query_scalar("SELECT id FROM olympus.release_observation WHERE run_id = $1")
                .bind(run.as_uuid())
                .fetch_one(&self.db.admin)
                .await
                .expect("observation");
        let sample = RawSample {
            kind: SampleKind::Restarts,
            observed_at: start + Duration::seconds(120),
            value: 2.0,
            namespace: "apps-production".into(),
            deployment: "constant-learning".into(),
            series: "constant-learning-7d9f-abc/app".into(),
            image_digest: Some(digest),
        };
        observations.ingest(id, vec![sample]).await.expect("ingest");
        self.clock.set(start + Duration::seconds(200));
        observations.evaluate(id, false).await.expect("evaluate");
    }
}

#[tokio::test]
async fn incidents_are_listed_newest_first_with_target_run_and_task() {
    let world = world().await;
    let (status, body) = world.get(world.project, OWNER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"incidents": []}));
    let first = world.prepare("INC-1").await;
    let second = world.prepare("INC-2").await;
    world.regression(first, '1', "701").await;
    world.regression(second, '2', "702").await;
    let (status, body) = world.get(world.project, OBSERVER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let listed = body["incidents"].as_array().expect("incidents");
    assert_eq!(listed.len(), 2, "{body}");
    let (newest, oldest) = (&listed[0], &listed[1]);
    assert_eq!(newest["run_id"], second.to_string());
    assert_eq!(oldest["run_id"], first.to_string());
    assert_eq!(oldest["target"], "constant-learning-production");
    assert_eq!(oldest["namespace"], "apps-production");
    assert_eq!(oldest["deployment"], "constant-learning");
    assert_eq!(oldest["severity"], "blocking");
    assert_eq!(oldest["signals"], json!(["restarts"]));
    assert_eq!(oldest["image_digest"], release_digest('1'));
    assert_eq!(oldest["observation_status"], "finding");
    assert!(
        oldest["summary"]
            .as_str()
            .expect("summary")
            .contains("Release regression"),
        "{body}"
    );
    assert!(oldest["task_id"].is_string(), "{body}");
    assert!(oldest["task_key"].is_string(), "{body}");
    assert_eq!(oldest["suppressed_reason"], Value::Null);
    assert_eq!(newest["task_id"], Value::Null);
    assert_eq!(newest["suppressed_reason"], "open_incident_exists");
    let mut keys: Vec<&String> = oldest.as_object().expect("incident").keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "created_at",
            "deployment",
            "finding_id",
            "generation",
            "id",
            "image_digest",
            "namespace",
            "observation_status",
            "run_id",
            "run_task_id",
            "severity",
            "signals",
            "source_sha",
            "summary",
            "suppressed_reason",
            "target",
            "task_id",
            "task_key",
            "task_title"
        ]
    );
}

#[tokio::test]
async fn incidents_stay_in_their_project() {
    let world = world().await;
    let run = world.prepare("INC-1").await;
    world.regression(run, '1', "701").await;
    let (status, body) = world.get(world.other, OWNER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"incidents": []}));
    for (project, token) in [
        (world.project.to_string(), STRANGER),
        (world.other.to_string(), OBSERVER),
        (new_id().to_string(), OWNER),
        ("not-a-project".to_owned(), OWNER),
    ] {
        let (status, body) = world.get(&project, token).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{project} {body}");
        assert_eq!(body["error"]["code"], "project_not_found", "{body}");
    }
    let (status, _) = world.get(world.project, "no-session").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
