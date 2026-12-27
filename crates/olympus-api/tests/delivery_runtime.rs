//! Focused API contracts for agent-delivery T14.

// reason: test code spawns the product processes and reads their environment and the clock
#![allow(clippy::disallowed_methods)]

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
    PgRunCommands, PgTaskBoard,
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
        serde_json::to_string_pretty(&runtime_settings::manifest()).expect("fixture")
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
    let document: Value = serde_json::from_str(&generated).expect("fixture");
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
        assert!(entry["secret_keys"].as_array().expect("fixture").iter().any(|e| e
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
            olympus_testkit::binaries::production_orchestrator(),
        ),
    ] {
        let required: Vec<_> = manifest["binaries"][binary]["environment"]
            .as_array()
            .expect("fixture")
            .iter()
            .filter(|item| item["required_in_live"] == true)
            .map(|item| item["name"].as_str().expect("fixture"))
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
                let stderr = String::from_utf8(out.stderr).expect("fixture");
                assert!(!stderr.contains(SENTINEL), "{binary} leaked a value");
                assert!(out.stdout.is_empty(), "{binary} announced startup");
                let lines: Vec<_> = stderr.lines().collect();
                assert_eq!(lines.len(), 1, "{binary} missing {name}: {stderr}");
                assert_eq!(
                    serde_json::from_str::<Value>(lines[0]).expect("fixture"),
                    json!({"event":"startup_failed", "reason":"missing_config", "name": name})
                );
            }
        }
    }
}

fn state_without_db() -> AppState {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://olympus_app@127.0.0.1:1/none")
        .expect("fixture");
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
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .expect("fixture"),
            )
            .await
            .expect("fixture");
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
        Ok(self
            .head
            .lock()
            .expect("fixture")
            .clone()
            .map(|sha| MirrorHead {
                branch: "main".into(),
                sha,
            }))
    }
    async fn default_head_for_repository(
        &self,
        slug: &str,
        repository: &str,
    ) -> Result<Option<MirrorHead>, MirrorError> {
        if self.bound_repository.lock().expect("fixture").as_deref() != Some(repository) {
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
        .oneshot(request.body(Body::from(body.to_string())).expect("fixture"))
        .await
        .expect("fixture");
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("fixture");
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// A project bound to `fixture/first` whose mirror head the test controls, and an owner session.
struct Start {
    db: TestDb,
    app: axum::Router,
    mirror: Arc<Mirror>,
    delivery: PgDeliveryAdmin,
    project: olympus_domain::ids::ProjectId,
    task: String,
}

impl Start {
    async fn new() -> Self {
        let db = TestDb::fresh().await;
        let project = create_project_with_default_workflow(
            &db.app,
            &SystemClock,
            "fixture",
            "Fixture",
            &Actor::System,
        )
        .await
        .expect("fixture");
        let task = fixtures::insert_task(&db, project, "T-1", "Fixture task")
            .await
            .id
            .to_string();
        // Only a queued task can be started through the task route.
        sqlx::query(
            "UPDATE olympus.task SET lifecycle='queued', queue_position=1 WHERE project_id=$1",
        )
        .bind(project.as_uuid())
        .execute(&db.admin)
        .await
        .expect("fixture");
        let member = new_id();
        sqlx::query("INSERT INTO member (id,issuer,subject,display_name,role) VALUES ($1,'https://issuer.example',$2,'Fixture','owner'::member_role)")
            .bind(member).bind(member.to_string()).execute(&db.app).await.expect("fixture");
        sqlx::query("INSERT INTO session (id,token_hash,member_id,csrf_token,auth_time,expires_at) VALUES ($1,sha256($2::bytea),$3,'csrf-fixture',now(),now()+interval '1 hour')")
            .bind(new_id()).bind(b"fixture-session".as_slice()).bind(member).execute(&db.app).await.expect("fixture");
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
            .expect("fixture");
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
        state.runs =
            Arc::new(PgRunCommands::new(db.app.clone(), clock.clone()).with_mirror(mirror.clone()));
        state.tasks = Arc::new(PgTaskBoard::new(db.app.clone(), clock).with_mirror(mirror.clone()));
        let auth = AuthConfig::from_lookup(|name| match name {
            "OLYMPUS_ENV" => Some("development".into()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
            _ => None,
        })
        .expect("fixture");
        Self {
            app: build_router_with_auth(state, auth),
            db,
            mirror,
            delivery,
            project,
            task,
        }
    }

    /// Both start routes with the body that each one takes.
    fn routes(&self, revision: &str) -> [(String, Value); 2] {
        let project = self.project;
        let task = &self.task;
        [
            (
                format!("/api/v1/projects/{project}/runs"),
                json!({"task_id":task, "expected_task_revision":1,"source_revision":revision,
                    "role_policy":{"schema_version":1,"roles":{}},
                    "budget":{"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null},
                    "route":{"schema_version":1,"kind":"production_only","targets":["production"]}}),
            ),
            (
                format!("/api/v1/projects/{project}/tasks/{task}/start"),
                json!({"expected_task_revision":1,"source_revision":revision}),
            ),
        ]
    }

    async fn runs(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM olympus.run WHERE project_id=$1")
            .bind(self.project.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .expect("fixture")
    }

    async fn post(&self, path: &str, body: &Value, key: &str) -> (StatusCode, Value) {
        send(&self.app, "POST", path, body.clone(), key, true).await
    }

    async fn revision(&self, cookie: bool) -> (StatusCode, Value) {
        let path = format!("/api/v1/projects/{}/source-revision", self.project);
        send(&self.app, "GET", &path, Value::Null, "key", cookie).await
    }

    async fn rebind(&self, repository: &str) {
        self.delivery
            .set_repository(
                &Actor::System,
                "fixture",
                repository,
                "candidate-build.yml",
                None,
            )
            .await
            .expect("fixture");
    }
}

#[tokio::test]
async fn start_resolves_fetched_revision() {
    for route in 0..2 {
        let start = Start::new().await;
        assert_eq!(start.revision(false).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            start.revision(true).await,
            (StatusCode::OK, json!({"source_revision": FIRST}))
        );
        let (path, body) = &start.routes(SECOND)[route];
        let (status, answer) = start.post(path, body, "mismatch").await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {answer}");
        let (path, body) = &start.routes(FIRST)[route];
        *start.mirror.head.lock().expect("fixture") = None;
        let (status, answer) = start.post(path, body, "missing").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {answer}");
        *start.mirror.head.lock().expect("fixture") = Some(FIRST.into());
        // Another repository, and then a failed refresh, leave nothing to start from.
        start.rebind("fixture/second").await;
        assert_eq!(
            start.revision(true).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let (status, answer) = start.post(path, body, "rebound").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {answer}");
        start.rebind("fixture/first").await;
        *start.mirror.bound_repository.lock().expect("fixture") = None;
        let (status, answer) = start.post(path, body, "failed-refresh").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}: {answer}");
        assert_eq!(start.runs().await, 0, "refused starts create no run");
        *start.mirror.bound_repository.lock().expect("fixture") = Some("fixture/first".into());
        // The newest fetched head is the one that starts.
        *start.mirror.head.lock().expect("fixture") = Some(SECOND.into());
        let (path, body) = &start.routes(SECOND)[route];
        let (status, answer) = start.post(path, body, "newest").await;
        assert_eq!(status, StatusCode::CREATED, "{path}: {answer}");
        assert_eq!(answer["run"]["source_revision"], SECOND);
    }
}

#[tokio::test]
async fn start_replays_after_head_changes() {
    for route in 0..2 {
        let start = Start::new().await;
        let (path, mut body) = start.routes(FIRST)[route].clone();
        let (status, initial) = start.post(&path, &body, "same-key").await;
        assert_eq!(status, StatusCode::CREATED, "{path}: {initial}");
        *start.mirror.head.lock().expect("fixture") = Some(SECOND.into());
        for repository in ["fixture/first", "fixture/second"] {
            start.rebind(repository).await;
            let (status, replay) = start.post(&path, &body, "same-key").await;
            assert_eq!(status, StatusCode::OK, "{path}: {replay}");
            assert_eq!(replay["run"]["id"], initial["run"]["id"]);
            assert_eq!(replay["run"]["source_revision"], FIRST);
        }
        body["source_revision"] = json!(SECOND);
        let (status, answer) = start.post(&path, &body, "same-key").await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {answer}");
        assert_eq!(start.runs().await, 1);
    }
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
    let scratch = tempfile::tempdir().expect("fixture");
    let settings = WorktreeSettings {
        repo_cache: scratch.path().join("mirror"),
        worktree_root: scratch.path().join("worktrees"),
        bundle_max_bytes: 209_715_200,
    };
    std::fs::create_dir_all(&settings.repo_cache).expect("fixture");
    std::fs::create_dir_all(&settings.worktree_root).expect("fixture");
    let mirror = GitMirror::new(&settings);
    let repository = github.repo_dir("fixture/first");
    let before = mirror
        .fetch("fixture", repository.to_str().expect("fixture"))
        .await
        .expect("fixture");
    let marker = settings
        .repo_cache
        .join("fixture.git/olympus-fetch-repository");
    std::fs::write(&marker, "fixture/first").expect("fixture");
    assert_eq!(
        mirror
            .default_head_for_repository("fixture", "FIXTURE/FIRST")
            .await
            .expect("fixture")
            .expect("fixture")
            .sha,
        before.sha
    );
    assert!(
        mirror
            .default_head_for_repository("fixture", "fixture/second")
            .await
            .expect("fixture")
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
        mirror
            .default_head("fixture")
            .await
            .expect("fixture")
            .is_some(),
        "old Git objects remain"
    );
    assert!(
        mirror
            .default_head_for_repository("fixture", "fixture/first")
            .await
            .expect("fixture")
            .is_none(),
        "failed fetch must invalidate the old binding"
    );
}

#[tokio::test]
async fn portal_assets_and_api_404() {
    let root = tempfile::tempdir().expect("fixture");
    std::fs::write(
        root.path().join("index.html"),
        "<html>fixture portal</html>",
    )
    .expect("fixture");
    std::fs::create_dir(root.path().join("assets")).expect("fixture");
    std::fs::write(root.path().join("assets/app.js"), "console.log(1)").expect("fixture");
    let outside = tempfile::NamedTempFile::new().expect("fixture");
    std::fs::write(outside.path(), "outside-the-root").expect("fixture");
    std::os::unix::fs::symlink(outside.path(), root.path().join("assets/link.js"))
        .expect("fixture");
    let app = build_router(state_without_db().with_portal_root(root.path().to_path_buf()));
    let get = async |path: &str| {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .expect("fixture"),
            )
            .await
            .expect("fixture");
        let status = response.status();
        let kind = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("fixture");
        (status, kind, String::from_utf8_lossy(&body).into_owned())
    };
    for path in ["/", "/runs/123"] {
        let (status, kind, body) = get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(kind.starts_with("text/html"), "{path}: {kind}");
        assert_eq!(body, "<html>fixture portal</html>");
    }
    let (status, kind, body) = get("/assets/app.js").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "console.log(1)"));
    assert!(kind.starts_with("text/javascript"), "{kind}");
    for path in [
        "/api",
        "/api/unknown",
        "/assets/missing.js",
        "/assets/link.js",
        "/assets/../index.html",
        "/assets/%2e%2e/secret",
    ] {
        let (status, _, body) = get(path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!body.contains("outside-the-root") && !body.contains("fixture portal"));
    }
}

/// A database with one project, and the real `olympus-admin` binary against it.
struct Admin {
    db: TestDb,
    files: tempfile::TempDir,
}

impl Admin {
    async fn new() -> (Self, String) {
        let admin = Self {
            db: TestDb::fresh().await,
            files: tempfile::tempdir().expect("fixture"),
        };
        let project =
            admin.ok(&["register-project", "--slug", "fixture", "--name", "Fixture"])["project_id"]
                .as_str()
                .expect("fixture")
                .to_owned();
        (admin, project)
    }

    fn output(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_olympus-admin"))
            .args(args)
            .env_clear()
            .env("OLYMPUS_ENV", "development")
            .env(
                "OLYMPUS_DATABASE_URL",
                self.db.url_for("olympus_app", &self.db.name),
            )
            .env("OLYMPUS_DB_POOL_MAX", "2")
            .output()
            .expect("run olympus-admin")
    }

    fn ok(&self, args: &[&str]) -> Value {
        let out = self.output(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice(&out.stdout).expect("one JSON result")
    }

    fn usage_error(&self, args: &[&str]) {
        let out = self.output(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
    }

    fn file(&self, name: &str, content: &str) -> String {
        let path = self.files.path().join(name);
        std::fs::write(&path, content).expect("fixture");
        path.to_str().expect("fixture").to_owned()
    }

    async fn audits(&self, event: &str) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM olympus.audit_event WHERE event_name = $1")
            .bind(event)
            .fetch_one(&self.db.admin)
            .await
            .expect("count audit events")
    }
}

#[tokio::test]
async fn admin_publishes_profiles_allowlist_workflow_and_accounts() {
    let (admin, project) = Admin::new().await;
    let workflow = ["publish-agent-workflow", "--slug", "fixture"];
    let first = admin.ok(&workflow);
    assert_eq!(first["event"], "workflow_published");
    assert_eq!(first["project_id"], project.as_str());
    assert_eq!(first["workflow_key"], "default");
    assert_eq!(first["created"], true);
    let again = admin.ok(&workflow);
    assert_eq!(again["created"], false);
    assert_eq!(again["revision"], first["revision"]);

    let account = [
        "register-provider-account",
        "--slug",
        "fixture",
        "--name",
        "main",
        "--secret-ref",
        "olympus-provider-sentinel",
    ];
    let registered = admin.ok(&account);
    assert_eq!(registered["event"], "provider_account_registered");
    assert_eq!(registered["client"], "claude_code");
    assert_eq!(registered["billing_mode"], "subscription");
    assert_eq!(registered["concurrency_limit"], 1);
    assert_eq!(registered["created"], true);
    let repeated = admin.ok(&account);
    assert_eq!(repeated["created"], false);
    assert_eq!(repeated["account_id"], registered["account_id"]);
    for answer in [&registered, &repeated] {
        assert!(!answer.to_string().contains("sentinel"), "{answer}");
    }

    let profile = json!({"project_id": project, "role": "developer", "profile_key": "developer",
        "client": "claude_code", "model": "claude-sonnet-4-5", "effort": "medium",
        "instructions": "Do the fixture work.", "tools": ["read", "edit"],
        "budget": {"max_turns":40, "max_tokens":null, "max_wall_ms":600000, "max_run_tokens":null},
        "failover":{"allow_account_failover":false, "allow_runtime_failover":false}});
    let file = admin.file("developer.json", &profile.to_string());
    let publish = [
        "publish-role-profile",
        "--project-id",
        &project,
        "--file",
        &file,
    ];
    let published = admin.ok(&publish);
    assert_eq!(published["event"], "role_profile_published");
    assert_eq!(published["profile_key"], "developer");
    assert_eq!(published["revision"], 1);
    assert_eq!(admin.audits("agent.profile.published").await, 1);
    let other = new_id().to_string();
    let mut foreign = publish;
    foreign[2] = &other;
    admin.usage_error(&foreign);
    let broken = admin.file("broken.json", "{");
    let mut invalid = publish;
    invalid[4] = &broken;
    admin.usage_error(&invalid);

    let hosts = admin.file("hosts.json", "[\"api.anthropic.com\"]");
    let allow = [
        "publish-egress-allowlist",
        "--project-id",
        &project,
        "--role",
        "developer",
        "--hosts-file",
        &hosts,
    ];
    let allowed = admin.ok(&allow);
    assert_eq!(allowed["event"], "egress_allowlist_published");
    assert_eq!(allowed["role"], "developer");
    assert_eq!(allowed["revision"], 1);
    assert_eq!(admin.audits("agent.egress_allowlist.published").await, 1);
    admin.usage_error(&[
        "publish-egress-allowlist",
        "--project-id",
        &project,
        "--role",
        "nobody",
        "--hosts-file",
        &hosts,
    ]);
}

#[tokio::test]
async fn admin_sets_repository_merge_and_grants() {
    let (admin, project) = Admin::new().await;
    let set = [
        "set-repository",
        "--slug",
        "fixture",
        "--repo",
        "fixture/first",
    ];
    for _ in 0..2 {
        let answer = admin.ok(&set);
        assert_eq!(answer["event"], "repository_set");
        assert_eq!(answer["repository"], "fixture/first");
        assert_eq!(answer["ci_workflow"], "candidate-build.yml");
    }
    assert!(admin.audits("delivery.repository.set").await >= 1);
    let auto_merge = async || -> bool {
        sqlx::query_scalar("SELECT auto_merge FROM olympus.project_repository")
            .fetch_one(&admin.db.admin)
            .await
            .expect("fixture")
    };
    assert!(!auto_merge().await, "automatic merge is off by default");
    let merge = [
        "set-automatic-merge",
        "--project-id",
        &project,
        "--enabled",
        "true",
    ];
    let answer = admin.ok(&merge);
    assert_eq!(answer["event"], "automatic_merge_set");
    assert_eq!(answer["enabled"], true);
    assert!(auto_merge().await);
    assert_eq!(admin.audits("delivery.automatic_merge.set").await, 1);
    let mut wrong = merge;
    wrong[4] = "yes";
    admin.usage_error(&wrong);
    admin.usage_error(&[
        "set-automatic-merge",
        "--project-id",
        &project,
        "--project-id",
        &project,
    ]);

    let protect = [
        "protect-path",
        "--project-id",
        &project,
        "--pattern",
        "/tools/deployment/**",
    ];
    assert_eq!(admin.ok(&protect)["created"], true);
    assert_eq!(admin.ok(&protect)["created"], false);

    let issued = admin.ok(&[
        "issue-execution-grant",
        "--project-id",
        &project,
        "--namespace",
        "olympus-agents",
        "--roles",
        "developer,qa",
        "--expires-at",
        "2099-01-01T00:00:00Z",
    ]);
    assert_eq!(issued["event"], "execution_grant_issued");
    let grant = issued["grant_id"].as_str().expect("fixture");
    let revoke = [
        "revoke-execution-grant",
        "--project-id",
        &project,
        "--grant-id",
        grant,
    ];
    let revoked = admin.ok(&revoke);
    assert_eq!(revoked["event"], "execution_grant_revoked");
    assert_eq!(revoked["was_active"], true);
    assert_eq!(admin.ok(&revoke)["was_active"], false);
    assert_eq!(admin.audits("agent.grant.issued").await, 1);
    assert!(admin.audits("agent.grant.revoked").await >= 1);
}

#[allow(dead_code)]
#[path = "../../olympus-orchestrator/tests/delivery_runtime/process.rs"]
mod process;

/// The fixture orchestrator fetches a private repository with a token that only the environment
/// of `git` holds: not its arguments, not a file of the mirror, not the log.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn private_fetch_does_not_disclose_token() {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let binary = olympus_testkit::binaries::fixture_orchestrator();
    let fixture = process::Fixture::start().await;
    fixture.configure_delivery();
    let shim = tempfile::tempdir().expect("fixture");
    let arguments = shim.path().join("arguments");
    let found = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("fixture");
    let git = String::from_utf8(found.stdout)
        .expect("fixture")
        .trim()
        .to_owned();
    olympus_testkit::executable::write_executable(
        &shim.path().join("git"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{git}' \"$@\"\n",
            arguments.display()
        ),
    );
    let log = shim.path().join("log");
    let file = std::fs::File::create(&log).expect("fixture");
    let mut command = fixture.orchestrator(&binary);
    let path = std::env::var("PATH").expect("fixture");
    command
        .env("PATH", format!("{}:{path}", shim.path().display()))
        .stdout(file.try_clone().expect("fixture"))
        .stderr(file);
    let worker = process::Process(command.spawn().expect("start fixture orchestrator"));
    let marker = fixture
        .dirs
        .path()
        .join("mirrors/constant-learning.git/olympus-fetch-repository");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    while !marker.is_file() {
        assert!(tokio::time::Instant::now() < deadline, "no fetch");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    drop(worker);

    let tokens = fixture.github.issued_tokens();
    assert!(!tokens.is_empty(), "a token was minted");
    let secrets: Vec<String> = tokens
        .iter()
        .flat_map(|token| {
            [
                token.clone(),
                STANDARD.encode(format!("x-access-token:{token}")),
            ]
        })
        .collect();
    let recorded = std::fs::read_to_string(&arguments).expect("fixture");
    assert!(
        recorded.contains("fetch"),
        "the shim saw the fetch: {recorded}"
    );
    let mut texts = vec![recorded.into_bytes(), std::fs::read(&log).expect("fixture")];
    let mut directories = vec![fixture.dirs.path().join("mirrors")];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory).expect("fixture") {
            let entry = entry.expect("fixture");
            if entry.file_type().expect("fixture").is_dir() {
                directories.push(entry.path());
            } else {
                texts.push(std::fs::read(entry.path()).expect("fixture"));
            }
        }
    }
    for text in texts {
        for secret in &secrets {
            assert!(
                !text
                    .windows(secret.len())
                    .any(|window| window == secret.as_bytes()),
                "a token was disclosed"
            );
        }
    }
}
