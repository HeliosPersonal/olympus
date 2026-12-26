//! Focused API contracts for agent-delivery T14.

use async_trait::async_trait;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::delivery::ports::DeliveryAdmin;
use olympus_app::worktrees::mirror::{
    MirrorError, MirrorHead, MirrorSourceRevision, RepositoryMirror,
};
use olympus_domain::domain::actor::Actor;
use olympus_platform::{clock::SystemClock, runtime_settings};
use olympus_postgres::{
    PgRunCommands,
    delivery::PgDeliveryAdmin,
    workflow::{role_branch::PgRoleBranches, seed::create_project_with_default_workflow},
};
use olympus_testkit::{TestDb, fixtures, new_id};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

const FIRST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SECOND: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SENTINEL: &str = "fixture-secret-value-not-for-output";

#[test]
fn catalogue_matches_runtime_settings() {
    let generated = format!(
        "{}\n",
        serde_json::to_string_pretty(&runtime_settings::manifest()).unwrap()
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/features/agent-delivery/runtime-settings.json");
    let checked_in =
        std::fs::read_to_string(path).expect("runtime settings inventory must be published");
    assert_eq!(
        generated, checked_in,
        "generate the inventory from the shared catalogue"
    );
    assert!(!generated.contains(SENTINEL));
    let document: Value = serde_json::from_str(&generated).unwrap();
    assert_eq!(document["schema_version"], 1);
    for binary in ["olympus-api", "olympus-orchestrator", "olympus-admin"] {
        let entry = &document["binaries"][binary];
        assert_eq!(entry["database_roles"], json!(["olympus_app"]));
        for field in ["environment", "secret_keys"] {
            let entries = entry[field].as_array().expect("catalogue array");
            let names: Vec<_> = entries
                .iter()
                .map(|e| e["name"].as_str().expect("name"))
                .collect();
            assert!(
                names.windows(2).all(|pair| pair[0] < pair[1]),
                "{binary}.{field} must be sorted and unique"
            );
        }
        assert!(entry["secret_keys"].as_array().unwrap().iter().any(|e| e
            == &json!({"name":"OLYMPUS_DATABASE_URL", "source":"olympus-secrets/database-url"})));
    }
    assert!(
        !document["binaries"]["olympus-api"]["secret_keys"]
            .to_string()
            .contains("OLYMPUS_GITHUB_APP_PRIVATE_KEY")
    );
}

#[test]
fn missing_live_setting_names_only() {
    let manifest = runtime_settings::manifest();
    for (binary, path) in [
        (
            "olympus-api",
            PathBuf::from(env!("CARGO_BIN_EXE_olympus-api")),
        ),
        (
            "olympus-admin",
            PathBuf::from(env!("CARGO_BIN_EXE_olympus-admin")),
        ),
        (
            "olympus-orchestrator",
            PathBuf::from(
                std::env::var_os("OLYMPUS_T14_PRODUCTION_BIN")
                    .expect("production binary path required"),
            ),
        ),
    ] {
        let required: Vec<_> = manifest["binaries"][binary]["environment"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["required_in_live"] == true)
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        for name in &required {
            for empty in [false, true] {
                let mut cmd = Command::new(&path);
                cmd.env_clear().env("OLYMPUS_ENV", "production");
                for key in &required {
                    cmd.env(key, SENTINEL);
                }
                if empty {
                    cmd.env(name, "");
                } else {
                    cmd.env_remove(name);
                }
                if binary == "olympus-admin" {
                    cmd.args(["set-job-cap", "1"]);
                }
                let out = cmd.output().expect("start binary");
                assert_eq!(
                    out.status.code(),
                    Some(78),
                    "{binary} missing {name}: {out:?}"
                );
                let stderr = String::from_utf8(out.stderr).unwrap();
                assert!(!stderr.contains(SENTINEL), "{binary} leaked a value");
                assert!(out.stdout.is_empty(), "{binary} announced startup");
                let lines: Vec<_> = stderr.lines().collect();
                assert_eq!(lines.len(), 1, "{binary} missing {name}: {stderr}");
                assert_eq!(
                    serde_json::from_str::<Value>(lines[0]).unwrap(),
                    json!({"event":"startup_failed", "reason":"missing_config", "name": name})
                );
            }
        }
    }
}

fn state_without_db() -> AppState {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://olympus_app@127.0.0.1:1/none")
        .unwrap();
    AppState::new(pool, Arc::new(SystemClock))
}

#[tokio::test]
async fn portal_rejects_traversal_and_unknown_api_paths() {
    for path in [
        "/api/unknown",
        "/assets/%2e%2e/secret",
        "/assets/%2Fetc%2Fpasswd",
        "/assets/%5csecret",
    ] {
        let response = build_router(state_without_db())
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

struct Mirror {
    head: Mutex<Option<String>>,
    bound_repository: Mutex<Option<String>>,
}
#[async_trait]
impl RepositoryMirror for Mirror {
    async fn fetch(&self, _: &str, _: &str) -> Result<MirrorHead, MirrorError> {
        panic!("the API must not fetch")
    }
    async fn default_head(&self, _: &str) -> Result<Option<MirrorHead>, MirrorError> {
        Ok(self.head.lock().unwrap().clone().map(|sha| MirrorHead {
            branch: "main".into(),
            sha,
        }))
    }
    async fn default_head_for_repository(
        &self,
        slug: &str,
        repository: &str,
    ) -> Result<Option<MirrorHead>, MirrorError> {
        if self.bound_repository.lock().unwrap().as_deref() != Some(repository) {
            return Ok(None);
        }
        self.default_head(slug).await
    }
}

async fn send(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Value,
    key: &str,
    cookie: bool,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "olympus.example.com")
        .header("origin", "https://olympus.example.com")
        .header("x-csrf-token", "csrf-fixture")
        .header("idempotency-key", key)
        .header("content-type", "application/json");
    if cookie {
        request = request.header("cookie", "olympus_session=fixture-session");
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn start_resolves_fetched_revision_and_replays_after_head_changes() {
    let db = TestDb::fresh().await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        "fixture",
        "Fixture",
        &Actor::System,
    )
    .await
    .unwrap();
    let task = fixtures::insert_task(&db, project, "T-1", "Fixture task").await;
    let member = new_id();
    sqlx::query("INSERT INTO member (id,issuer,subject,display_name,role) VALUES ($1,'https://issuer.example',$2,'Fixture','owner'::member_role)")
        .bind(member).bind(member.to_string()).execute(&db.app).await.unwrap();
    sqlx::query("INSERT INTO session (id,token_hash,member_id,csrf_token,auth_time,expires_at) VALUES ($1,sha256($2::bytea),$3,'csrf-fixture',now(),now()+interval '1 hour')")
        .bind(new_id()).bind(b"fixture-session".as_slice()).bind(member).execute(&db.app).await.unwrap();
    let delivery = PgDeliveryAdmin::new(db.app.clone(), Arc::new(SystemClock));
    delivery
        .set_repository(
            &Actor::System,
            "fixture",
            "fixture/first",
            "candidate-build.yml",
            None,
        )
        .await
        .unwrap();
    let mirror = Arc::new(Mirror {
        head: Mutex::new(Some(FIRST.into())),
        bound_repository: Mutex::new(Some("fixture/first".into())),
    });
    let clock = Arc::new(SystemClock);
    let mut state = AppState::new(db.app.clone(), clock.clone());
    state.source_revision = Some(Arc::new(MirrorSourceRevision::new(
        Arc::new(PgRoleBranches::new(db.app.clone(), clock.clone())),
        mirror.clone(),
    )));
    state.runs = Arc::new(PgRunCommands::new(db.app.clone(), clock).with_mirror(mirror.clone()));
    let auth = AuthConfig::from_lookup(|name| match name {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
        _ => None,
    })
    .unwrap();
    let app = build_router_with_auth(state, auth);
    let revision_path = format!("/api/v1/projects/{project}/source-revision");
    assert_eq!(
        send(&app, "GET", &revision_path, Value::Null, "key", false)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(&app, "GET", &revision_path, Value::Null, "key", true).await,
        (StatusCode::OK, json!({"source_revision": FIRST}))
    );
    let path = format!("/api/v1/projects/{project}/runs");
    let mut body = json!({"task_id":task.id.to_string(), "expected_task_revision":1,"source_revision":SECOND,
        "role_policy":{"schema_version":1,"roles":{}},"budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},"route":{"schema_version":1,"kind":"production_only","targets":["production"]}});
    assert_eq!(
        send(&app, "POST", &path, body.clone(), "mismatch", true)
            .await
            .0,
        StatusCode::CONFLICT
    );
    *mirror.head.lock().unwrap() = None;
    body["source_revision"] = json!(FIRST);
    assert_eq!(
        send(&app, "POST", &path, body.clone(), "missing", true)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.run WHERE project_id=$1")
        .bind(project.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(count, 0, "refused starts must not create runs");
    *mirror.head.lock().unwrap() = Some(FIRST.into());
    let (status, initial) = send(&app, "POST", &path, body.clone(), "same-key", true).await;
    assert_eq!(status, StatusCode::CREATED, "{initial}");
    assert_eq!(initial["run"]["source_revision"], FIRST);
    *mirror.head.lock().unwrap() = Some(SECOND.into());
    let (status, replay) = send(&app, "POST", &path, body.clone(), "same-key", true).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["run"]["id"], initial["run"]["id"]);
    assert_eq!(replay["run"]["source_revision"], FIRST);
    // A changed repository must not reuse the previous repository's fetched head.
    delivery
        .set_repository(
            &Actor::System,
            "fixture",
            "fixture/second",
            "candidate-build.yml",
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        send(&app, "GET", &revision_path, Value::Null, "key", true)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        send(&app, "POST", &path, body.clone(), "new-repository", true)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        send(&app, "POST", &path, body.clone(), "same-key", true)
            .await
            .0,
        StatusCode::OK,
        "completed requests replay even when the binding changed"
    );
    // A failed refresh invalidates the binding even if old Git objects still exist.
    *mirror.bound_repository.lock().unwrap() = None;
    assert_eq!(
        send(&app, "GET", &revision_path, Value::Null, "key", true)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        send(&app, "POST", &path, body.clone(), "failed-refresh", true)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    body["source_revision"] = json!(SECOND);
    assert_eq!(
        send(&app, "POST", &path, body, "same-key", true).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn failed_private_fetch_invalidates_repository_binding() {
    use olympus_app::tools::InstallationToken;
    use olympus_integrations::{
        github::GithubEndpoints, mirror::GitMirror, settings::WorktreeSettings,
    };
    use olympus_testkit::github::FakeGithub;

    let github = FakeGithub::start(
        Arc::new(SystemClock),
        &["fixture/first"],
        &[("README", "fixture")],
    )
    .await;
    let scratch = tempfile::tempdir().unwrap();
    let settings = WorktreeSettings {
        repo_cache: scratch.path().join("mirror"),
        worktree_root: scratch.path().join("worktrees"),
        bundle_max_bytes: 209_715_200,
    };
    std::fs::create_dir_all(&settings.repo_cache).unwrap();
    std::fs::create_dir_all(&settings.worktree_root).unwrap();
    let mirror = GitMirror::new(&settings);
    let repository = github.repo_dir("fixture/first");
    let before = mirror
        .fetch("fixture", repository.to_str().unwrap())
        .await
        .unwrap();
    let marker = settings
        .repo_cache
        .join("fixture.git/olympus-fetch-repository");
    std::fs::write(&marker, "fixture/first").unwrap();
    assert_eq!(
        mirror
            .default_head_for_repository("fixture", "FIXTURE/FIRST")
            .await
            .unwrap()
            .unwrap()
            .sha,
        before.sha
    );
    assert!(
        mirror
            .default_head_for_repository("fixture", "fixture/second")
            .await
            .unwrap()
            .is_none()
    );
    let endpoints = GithubEndpoints {
        api_url: github.api_url(),
        // The loopback server speaks HTTP, so this valid HTTPS endpoint fails its TLS handshake.
        git_url: github.git_url().replacen("http://", "https://", 1),
    };
    let bad = InstallationToken::new("synthetic-invalid-token".into(), "fixture/first".into());
    assert!(
        mirror
            .fetch_github("fixture", &endpoints, &bad)
            .await
            .is_err()
    );
    assert!(
        mirror.default_head("fixture").await.unwrap().is_some(),
        "old Git objects remain"
    );
    assert!(
        mirror
            .default_head_for_repository("fixture", "fixture/first")
            .await
            .unwrap()
            .is_none(),
        "failed fetch must invalidate the old binding"
    );
}
