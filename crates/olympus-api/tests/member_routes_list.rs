//! `GET /api/v1/members` and the boundaries of the member writes.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::members::{MemberAdmin, MemberError};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    ids::{MemberId, ProjectId},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{PgMemberAdmin, workflow::seed::create_project_with_default_workflow};
use olympus_testkit::{TestDb, new_id};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

const OWNER_TOKEN: &str = "owner-session-token";
const OBSERVER_TOKEN: &str = "observer-session-token";
const CSRF: &str = "csrf-fixture";
const ORIGIN: &str = "https://olympus.example.com";

struct World {
    db: TestDb,
    router: Router,
    owner: Uuid,
    observer: Uuid,
    project: Uuid,
}

async fn add_member(db: &TestDb, role: &str, name: &str, token: &str, grant: Option<Uuid>) -> Uuid {
    let member = new_id();
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, $3, $4::member_role)")
        .bind(member).bind(format!("sentinel-subject-{name}")).bind(name).bind(role)
        .execute(&db.app).await.expect("member");
    sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, $4, now(), now() + interval '1 hour')")
        .bind(new_id()).bind(token.as_bytes()).bind(member).bind(CSRF)
        .execute(&db.app).await.expect("session");
    if let Some(project) = grant {
        sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)")
            .bind(member)
            .bind(project)
            .execute(&db.app)
            .await
            .expect("grant");
    }
    member
}

async fn world() -> World {
    let db = TestDb::fresh().await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "beta-main",
        "beta-main",
        &Actor::Owner(MemberId(new_id())),
    )
    .await
    .expect("default workflow")
    .0;
    let owner = add_member(&db, "owner", "Zoe Owner", OWNER_TOKEN, None).await;
    let observer = add_member(&db, "observer", "Anna", OBSERVER_TOKEN, Some(project)).await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some(ORIGIN.into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    World {
        db,
        router,
        owner,
        observer,
        project,
    }
}

impl World {
    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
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

    async fn get(&self, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .uri(uri)
            .header("host", "olympus.example.com");
        if let Some(token) = token {
            request = request.header("cookie", format!("olympus_session={token}"));
        }
        self.send(request.body(Body::empty()).expect("request"))
            .await
    }

    async fn post(
        &self,
        uri: &str,
        token: &str,
        origin: Option<&str>,
        csrf: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("host", "olympus.example.com")
            .header("content-type", "application/json")
            .header("cookie", format!("olympus_session={token}"));
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        if let Some(csrf) = csrf {
            request = request.header("x-csrf-token", csrf);
        }
        self.send(request.body(Body::from(body.to_string())).expect("request"))
            .await
    }

    async fn owner_post(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.post(uri, OWNER_TOKEN, Some(ORIGIN), Some(CSRF), body)
            .await
    }

    async fn status_of(&self, member: Uuid) -> String {
        sqlx::query_scalar("SELECT status::text FROM member WHERE id = $1")
            .bind(member)
            .fetch_one(&self.db.app)
            .await
            .expect("status")
    }
}

fn create_body(subject: &str, project: Uuid) -> Value {
    json!({"issuer":"https://issuer.example","subject":subject,"display_name":"Bob","role":"observer","project_ids":[project]})
}

fn role_body() -> Value {
    json!({"role":"observer","project_ids":[]})
}

#[tokio::test]
async fn owner_lists_members_without_issuer_or_subject() {
    let world = world().await;
    let (status, body) = world.get("/api/v1/members", Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"members":[
            {"id":world.owner,"display_name":"Zoe Owner","role":"owner","status":"active","project_ids":[]},
            {"id":world.observer,"display_name":"Anna","role":"observer","status":"active","project_ids":[world.project]},
        ]})
    );
    assert!(!body.to_string().contains("sentinel-subject"));
    assert!(!body.to_string().contains("issuer"));
}

#[tokio::test]
async fn only_the_owner_reads_and_writes_members() {
    let world = world().await;
    let (status, _) = world.get("/api/v1/members", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = world.get("/api/v1/members", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "forbidden");
    let writes = [
        (
            "/api/v1/members".to_owned(),
            create_body("bob", world.project),
        ),
        (
            format!("/api/v1/members/{}/revoke", world.observer),
            json!({}),
        ),
        (
            format!("/api/v1/members/{}/role", world.observer),
            role_body(),
        ),
    ];
    for (uri, body) in writes {
        let (status, answer) = world
            .post(&uri, OBSERVER_TOKEN, Some(ORIGIN), Some(CSRF), body.clone())
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(answer["error"]["code"], "forbidden", "{uri}");
        for (origin, csrf) in [
            (Some(ORIGIN), None),
            (Some(ORIGIN), Some("wrong")),
            (None, Some(CSRF)),
            (Some("https://evil.example"), Some(CSRF)),
        ] {
            let (status, answer) = world
                .post(&uri, OWNER_TOKEN, origin, csrf, body.clone())
                .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{uri} {origin:?} {csrf:?}");
            assert_eq!(answer["error"]["code"], "csrf_failed", "{uri}");
        }
    }
    assert_eq!(world.status_of(world.observer).await, "active");
    let members: i64 = sqlx::query_scalar("SELECT count(*) FROM member")
        .fetch_one(&world.db.app)
        .await
        .expect("count");
    assert_eq!(members, 2);
}

#[tokio::test]
async fn revoked_observer_loses_the_session_and_stays_listed() {
    let world = world().await;
    let (status, _) = world.get("/api/v1/projects", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    let uri = format!("/api/v1/members/{}/revoke", world.observer);
    let (status, _) = world.owner_post(&uri, json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = world.get("/api/v1/projects", Some(OBSERVER_TOKEN)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, body) = world.get("/api/v1/members", Some(OWNER_TOKEN)).await;
    assert_eq!(body["members"][1]["status"], "revoked", "{body}");
}

#[tokio::test]
async fn revoking_a_member_revokes_its_grants_and_ends_role_changes() {
    let world = world().await;
    let revoke = format!("/api/v1/members/{}/revoke", world.observer);
    let (status, _) = world.owner_post(&revoke, json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let live = "SELECT count(*) FROM project_grant WHERE member_id = $1 AND revoked_at IS NULL";
    let grants: i64 = sqlx::query_scalar(live)
        .bind(world.observer)
        .fetch_one(&world.db.app)
        .await
        .expect("grants");
    assert_eq!(grants, 0);
    let role = format!("/api/v1/members/{}/role", world.observer);
    let body = json!({"role":"observer","project_ids":[world.project]});
    let (status, answer) = world.owner_post(&role, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(answer["error"]["code"], "member_revoked");
    let grants: i64 = sqlx::query_scalar(live)
        .bind(world.observer)
        .fetch_one(&world.db.app)
        .await
        .expect("grants");
    assert_eq!(grants, 0);
}

#[tokio::test]
async fn the_owner_is_never_removed() {
    let world = world().await;
    for (uri, body) in [
        (format!("/api/v1/members/{}/revoke", world.owner), json!({})),
        (format!("/api/v1/members/{}/role", world.owner), role_body()),
    ] {
        let (status, answer) = world.owner_post(&uri, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{uri}");
        assert_eq!(answer["error"]["code"], "owner_is_immutable");
    }
    // The adapter refuses it too, and leaves the owner's sessions alone.
    let admin = PgMemberAdmin::new(world.db.app.clone());
    let owner = MemberId(world.owner);
    let refused = admin.revoke(owner, owner, SystemClock.now()).await;
    assert!(
        matches!(refused, Err(MemberError::OwnerImmutable)),
        "{refused:?}"
    );
    let grant = admin
        .set_observer_projects(
            owner,
            owner,
            vec![ProjectId(world.project)],
            SystemClock.now(),
        )
        .await;
    assert!(matches!(grant, Err(MemberError::OwnerImmutable)));
    let (status, _) = world.get("/api/v1/members", Some(OWNER_TOKEN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(world.status_of(world.owner).await, "active");
}

#[tokio::test]
async fn unknown_and_duplicate_members_are_refused() {
    let world = world().await;
    let uri = format!("/api/v1/members/{}/revoke", new_id());
    let (status, body) = world.owner_post(&uri, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "member_not_found");
    let (status, _) = world
        .owner_post("/api/v1/members", create_body("bob", world.project))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = world
        .owner_post("/api/v1/members", create_body("bob", world.project))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "member_exists");
}
