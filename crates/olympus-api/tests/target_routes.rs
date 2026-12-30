//! `GET` and `POST /api/v1/projects/{id}/release-targets`.

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_domain::ids::ProjectId;
use olympus_platform::clock::SystemClock;
use olympus_testkit::{ManualClock, TestDb, new_id, release::release_project};
use serde_json::{Value, json};
use tower::ServiceExt;

const OWNER: &str = "owner-session-token";
const OBSERVER: &str = "observer-session-token";
const STRANGER: &str = "stranger-session-token";
const CSRF: &str = "csrf-fixture";

struct World {
    db: TestDb,
    router: Router,
    project: ProjectId,
}

async fn world() -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(chrono::DateTime::UNIX_EPOCH));
    let project = release_project(&db, &clock, "constant-learning").await;
    let config = AuthConfig::from_lookup(|key| match key {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .expect("configuration");
    let router =
        build_router_with_auth(AppState::new(db.app.clone(), Arc::new(SystemClock)), config);
    let world = World {
        db,
        router,
        project,
    };
    world.member("owner", OWNER, None).await;
    world.member("observer", OBSERVER, Some(project)).await;
    world.member("observer", STRANGER, None).await;
    world
}

fn target() -> Value {
    json!({
        "target_id": "shop-staging",
        "namespace": "apps-staging",
        "deployment": "shop",
        "image_repo": "ghcr.io/example/shop",
        "public_host": "shop.example.com",
        "source_repository": "example/shop",
        "source_workflow": "example/shop/.github/workflows/build.yml@refs/heads/main",
        "deploy_repository": "example/infrastructure",
        "deploy_workflow": ".github/workflows/deploy.yml",
        "base_digest": null
    })
}

fn changed(key: &str, value: Value) -> Value {
    let mut body = target();
    body[key] = value;
    body
}

impl World {
    async fn member(&self, role: &str, token: &str, grant: Option<ProjectId>) {
        let member = new_id();
        sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::olympus.member_role)")
            .bind(member).bind(member.to_string()).bind(role)
            .execute(&self.db.app).await.expect("member");
        sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, $4, now(), now() + interval '1 hour')")
            .bind(new_id()).bind(token.as_bytes()).bind(member).bind(CSRF)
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

    async fn send(
        &self,
        method: &str,
        project: impl std::fmt::Display,
        session: &str,
        csrf: &str,
        body: String,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api/v1/projects/{project}/release-targets"))
            .header("host", "olympus.example.com")
            .header("origin", "https://olympus.example.com")
            .header("content-type", "application/json")
            .header("x-csrf-token", csrf)
            .header("cookie", format!("olympus_session={session}"))
            .body(Body::from(body))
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

    async fn list(&self, session: &str) -> (StatusCode, Value) {
        self.send("GET", self.project, session, CSRF, String::new())
            .await
    }

    async fn save(&self, body: &Value) -> (StatusCode, Value) {
        self.send("POST", self.project, OWNER, CSRF, body.to_string())
            .await
    }

    async fn audit(&self) -> Vec<(String, String, Value)> {
        sqlx::query_as("SELECT event_name, actor, payload FROM olympus.audit_event WHERE event_name LIKE 'release.target.%' ORDER BY seq")
            .fetch_all(&self.db.admin)
            .await
            .expect("audit")
    }
}

#[tokio::test]
async fn the_owner_registers_and_updates_a_target_with_an_audit_record() {
    let world = world().await;
    let (status, body) = world.list(OWNER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"targets": []}));

    let (status, body) = world.save(&target()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body, json!({"target": target()}));
    // The same values again change nothing and write no audit record.
    let (status, body) = world.save(&target()).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let update = changed("namespace", json!("apps-next"));
    let (status, body) = world.save(&update).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"target": update}));
    let (status, body) = world.list(OBSERVER).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"targets": [update]}));

    let audit = world.audit().await;
    let names: Vec<&str> = audit.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(
        names,
        ["release.target.registered", "release.target.updated"]
    );
    assert!(
        audit.iter().all(|row| row.1.starts_with("owner:")),
        "{audit:?}"
    );
    assert_eq!(
        audit[1].2,
        json!({"schema_version": 1, "target_id": "shop-staging"})
    );
}

#[tokio::test]
async fn the_base_digest_of_a_registered_target_cannot_be_changed() {
    let world = world().await;
    let first = changed("base_digest", json!(format!("sha256:{}", "1".repeat(64))));
    assert_eq!(world.save(&first).await.0, StatusCode::CREATED);
    // Omitted keeps what is stored; the release flow owns it from here on.
    let (status, body) = world.save(&target()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["target"]["base_digest"], first["base_digest"]);
    let other = changed("base_digest", json!(format!("sha256:{}", "2".repeat(64))));
    let (status, body) = world.save(&other).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "base_digest_fixed", "{body}");
    assert_eq!(world.list(OWNER).await.1["targets"][0], first);
}

#[tokio::test]
async fn an_invalid_target_is_refused() {
    let world = world().await;
    for body in [
        changed("target_id", json!("Shop Staging")),
        changed("namespace", json!("")),
        changed("public_host", json!("x".repeat(201))),
        changed("base_digest", json!("sha256:abc")),
    ] {
        let (status, answer) = world.save(&body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} {answer}");
        assert_eq!(answer["error"]["code"], "invalid_target", "{answer}");
    }
    for text in [changed("token", json!("x")).to_string(), "{".to_owned()] {
        let (status, answer) = world.send("POST", world.project, OWNER, CSRF, text).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
        assert_eq!(answer["error"]["code"], "invalid_request", "{answer}");
    }
    assert_eq!(world.list(OWNER).await.1, json!({"targets": []}));
    assert!(world.audit().await.is_empty());
}

#[tokio::test]
async fn only_the_owner_writes_and_foreign_projects_are_not_found() {
    let world = world().await;
    let body = target().to_string();
    let (status, answer) = world
        .send("POST", world.project, OBSERVER, CSRF, body.clone())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    let (status, answer) = world
        .send("POST", world.project, OWNER, "wrong", body.clone())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    for (method, project, session) in [
        ("GET", world.project.to_string(), STRANGER),
        ("POST", world.project.to_string(), STRANGER),
        ("GET", new_id().to_string(), OWNER),
        ("POST", new_id().to_string(), OWNER),
        ("GET", "not-a-project".to_owned(), OWNER),
    ] {
        let (status, answer) = world
            .send(method, &project, session, CSRF, body.clone())
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {project} {answer}");
        assert_eq!(answer["error"]["code"], "project_not_found", "{answer}");
    }
    assert_eq!(world.list("no-session").await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(world.list(OWNER).await.1, json!({"targets": []}));
}
