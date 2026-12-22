use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::execution::{Claim, StepEngine, WorkQueue};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId},
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::step_result::{StepReceipt, StepResult},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{PgExecution, workflow::seed::create_project_with_default_workflow};
use olympus_testkit::{TestDb, new_id};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

pub const OWNER: &str = "owner-session-token";
pub const OBSERVER: &str = "observer-session-token";
pub const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

pub struct World {
    pub db: TestDb,
    /// The observer has a grant on this project only.
    pub main: ProjectId,
    pub other: ProjectId,
}

async fn add_member(db: &TestDb, role: &str, token: &str, grant: Option<ProjectId>) {
    let member = new_id();
    sqlx::query("INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role)")
        .bind(member).bind(member.to_string()).bind(role).execute(&db.app).await.expect("member");
    sqlx::query("INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', now(), now() + interval '1 hour')")
        .bind(new_id()).bind(token.as_bytes()).bind(member).execute(&db.app).await.expect("session");
    if let Some(project) = grant {
        sqlx::query("INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)")
            .bind(member)
            .bind(project.0)
            .execute(&db.app)
            .await
            .expect("grant");
    }
}

pub fn brief() -> Value {
    json!({"schema_version":1,"expected_result":"The user can log in","acceptance_criteria":["A valid password opens the portal"],"notes":""})
}

/// The `error.code` of a response, with the status, so one assertion shows both.
pub fn refusal(response: &(StatusCode, Value)) -> (u16, &str) {
    (
        response.0.as_u16(),
        response.1["error"]["code"].as_str().unwrap_or(""),
    )
}

/// The names in `error.fields`.
pub fn field_names(body: &Value) -> Vec<&str> {
    body["error"]["fields"]
        .as_array()
        .map(|fields| fields.iter().filter_map(|f| f["field"].as_str()).collect())
        .unwrap_or_default()
}

impl World {
    pub async fn new() -> Self {
        let db = TestDb::fresh().await;
        let actor = Actor::Owner(MemberId(new_id()));
        let mut projects = Vec::new();
        for slug in ["main", "other"] {
            projects.push(
                create_project_with_default_workflow(&db.app, &SystemClock, slug, slug, &actor)
                    .await
                    .expect("seed the project"),
            );
        }
        let (main, other) = (projects[0], projects[1]);
        add_member(&db, "owner", OWNER, None).await;
        add_member(&db, "observer", OBSERVER, Some(main)).await;
        Self { db, main, other }
    }

    /// A path under the main project.
    pub fn path(&self, tail: &str) -> String {
        format!("/api/v1/projects/{}{tail}", self.main)
    }

    pub async fn request(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        key: Option<&str>,
        body: String,
    ) -> (StatusCode, Value) {
        let config = AuthConfig::from_lookup(|key| match key {
            "OLYMPUS_ENV" => Some("development".into()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
            _ => None,
        })
        .expect("configuration");
        let state = AppState::new(self.db.app.clone(), Arc::new(SystemClock));
        let app = build_router_with_auth(state, config);
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "olympus.example.com")
            .header("origin", "https://olympus.example.com")
            .header("x-csrf-token", "csrf-fixture")
            .header("content-type", "application/json");
        if let Some(token) = token {
            request = request.header("cookie", format!("olympus_session={token}"));
        }
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key);
        }
        let response = app
            .oneshot(request.body(Body::from(body)).expect("request must build"))
            .await
            .expect("router must respond");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body must be readable");
        // An unregistered route answers with an empty body; the status assertion reports it.
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// An owner GET under the main project.
    pub async fn get(&self, tail: &str) -> (StatusCode, Value) {
        self.request("GET", &self.path(tail), Some(OWNER), None, String::new())
            .await
    }

    /// An owner POST under the main project.
    pub async fn post(&self, tail: &str, body: Value) -> (StatusCode, Value) {
        self.request(
            "POST",
            &self.path(tail),
            Some(OWNER),
            None,
            body.to_string(),
        )
        .await
    }

    /// Creates a draft and returns its id.
    pub async fn create(&self, title: &str) -> String {
        let (status, body) = self.post("/tasks", json!({ "title": title })).await;
        assert_eq!(status, StatusCode::CREATED, "create {title}: {body}");
        body["task"]["id"].as_str().expect("task id").to_owned()
    }

    /// A task with a complete brief (revision 2), queued at `priority`.
    pub async fn queued(&self, title: &str, priority: i16) -> String {
        let task = self.create(title).await;
        let (status, body) = self
            .post(
                &format!("/tasks/{task}/edit"),
                json!({"expected_revision":1,"title":title,"brief":brief()}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "edit {title}: {body}");
        let (status, body) = self
            .post(
                &format!("/tasks/{task}/queue"),
                json!({ "priority": priority }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "queue {title}: {body}");
        task
    }

    pub async fn start(&self, task: &str, key: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.request(
            "POST",
            &self.path(&format!("/tasks/{task}/start")),
            Some(OWNER),
            key,
            body.to_string(),
        )
        .await
    }

    /// Queues a task, starts it and returns `(task, run)`.
    pub async fn running(&self, title: &str, key: &str) -> (String, String) {
        let task = self.queued(title, 3).await;
        let (status, body) = self
            .start(
                &task,
                Some(key),
                json!({"expected_task_revision":2,"source_revision":REVISION}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "start {title}: {body}");
        let run = body["run"]["id"].as_str().expect("run id").to_owned();
        (task, run)
    }

    fn engine(&self) -> PgExecution {
        PgExecution::new(self.db.app.clone(), Arc::new(SystemClock))
    }

    /// Claims the ready step of `node`.
    pub async fn claim(&self, node: &str) -> Claim {
        let claim = self
            .engine()
            .claim_next("worker", &ClaimConfig::default())
            .await
            .expect("claim")
            .expect("a ready step");
        assert_eq!(claim.node_key, node);
        claim
    }

    /// Claims the ready step of `node` and commits `result`.
    pub async fn finish(&self, node: &str, result: StepResult) {
        let claim = self.claim(node).await;
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: vec![],
            detail: json!({}),
        };
        self.engine()
            .commit_result(&Actor::Orchestrator("worker".into()), receipt)
            .await
            .expect("commit");
    }

    /// The JSON rows of `table` that belong to `run`, in id order.
    pub async fn rows(&self, table: &str, run: &str) -> Vec<Value> {
        sqlx::query_scalar(&format!(
            "SELECT to_jsonb(t) FROM olympus.{table} t WHERE run_id=$1::uuid ORDER BY id"
        ))
        .bind(run)
        .fetch_all(&self.db.admin)
        .await
        .expect("read rows")
    }

    pub async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }
}
