use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::{
    cost::CostSource,
    execution::{Claim, StepEngine, WorkQueue},
};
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
const HOST: &str = "olympus.example.com";

/// The ten nodes of the default graph, in graph order.
pub const DEFAULT_KEYS: [&str; 10] = [
    "context",
    "analysis",
    "developer",
    "qa",
    "join_dev_qa",
    "oracle_review",
    "oracle_gate",
    "ci",
    "approval",
    "deploy",
];

pub struct World {
    pub db: TestDb,
    /// The observer has a grant on this project only.
    pub main: ProjectId,
    pub other: ProjectId,
}

/// One answer of the router: status, ETag header, raw bytes and parsed JSON.
pub struct Reply {
    pub status: StatusCode,
    pub etag: Option<String>,
    pub bytes: Vec<u8>,
    pub json: Value,
}

impl Reply {
    /// The status and `error.code`, so one assertion shows both.
    pub fn refusal(&self) -> (u16, &str) {
        (
            self.status.as_u16(),
            self.json["error"]["code"].as_str().unwrap_or(""),
        )
    }
}

/// The ETag the route must send for `body`.
pub fn expected_etag(body: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("W/\"graph-{}\"", hex::encode(Sha256::digest(body)))
}

/// The node object of `key` in a graph response.
pub fn node<'a>(body: &'a Value, key: &str) -> &'a Value {
    body["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|n| n["node_key"] == key)
        .unwrap_or_else(|| panic!("node {key} missing: {body}"))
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

    /// The router with `cost` installed, or the default wiring (the recorded usage) for `None`.
    pub fn router(&self, cost: Option<Arc<dyn CostSource>>) -> Router {
        let config = AuthConfig::from_lookup(|key| match key {
            "OLYMPUS_ENV" => Some("development".into()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some("https://olympus.example.com".into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some("olympus.example.com".into()),
            _ => None,
        })
        .expect("configuration");
        let mut state = AppState::new(self.db.app.clone(), Arc::new(SystemClock));
        if let Some(cost) = cost {
            state = state.with_cost(cost);
        }
        build_router_with_auth(state, config)
    }

    /// The URI of `tail` under `project`.
    pub fn uri(project: ProjectId, tail: &str) -> String {
        format!("/api/v1/projects/{project}{tail}")
    }

    /// A GET through `router`, with an optional session and `If-None-Match`.
    pub async fn get(
        &self,
        router: &Router,
        uri: &str,
        token: Option<&str>,
        if_none_match: Option<&str>,
    ) -> Reply {
        let mut request = Request::builder()
            .method("GET")
            .uri(uri)
            .header("host", HOST)
            .header("origin", "https://olympus.example.com");
        if let Some(token) = token {
            request = request.header("cookie", format!("olympus_session={token}"));
        }
        if let Some(etag) = if_none_match {
            request = request.header("if-none-match", etag);
        }
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).expect("request must build"))
            .await
            .expect("router must respond");
        let status = response.status();
        let etag = response
            .headers()
            .get("etag")
            .map(|value| value.to_str().expect("ascii etag").to_owned());
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body must be readable")
            .to_vec();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply {
            status,
            etag,
            bytes,
            json,
        }
    }

    /// The owner's graph read of `run` on the main project, with the default wiring.
    pub async fn graph(&self, run: &str) -> Reply {
        let router = self.router(None);
        self.get(
            &router,
            &Self::uri(self.main, &format!("/runs/{run}/graph")),
            Some(OWNER),
            None,
        )
        .await
    }

    /// An owner POST to a full `uri`, with an optional idempotency key.
    pub async fn write(&self, uri: &str, key: Option<&str>, body: Value) -> (StatusCode, Value) {
        let router = self.router(None);
        let mut request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("host", HOST)
            .header("origin", "https://olympus.example.com")
            .header("x-csrf-token", "csrf-fixture")
            .header("content-type", "application/json")
            .header("cookie", format!("olympus_session={OWNER}"));
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key);
        }
        let response = router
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
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Creates a task in `project`, gives it a complete brief and queues it.
    pub async fn queued_in(&self, project: ProjectId, title: &str) -> String {
        let (status, body) = self
            .write(
                &Self::uri(project, "/tasks"),
                None,
                json!({ "title": title }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create {title}: {body}");
        let task = body["task"]["id"].as_str().expect("task id").to_owned();
        let (status, body) = self
            .write(
                &Self::uri(project, &format!("/tasks/{task}/edit")),
                None,
                json!({"expected_revision":1,"title":title,"brief":brief()}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "edit {title}: {body}");
        let (status, body) = self
            .write(
                &Self::uri(project, &format!("/tasks/{task}/queue")),
                None,
                json!({ "priority": 3 }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "queue {title}: {body}");
        task
    }

    /// Queues a task on the main project.
    pub async fn queued(&self, title: &str) -> String {
        self.queued_in(self.main, title).await
    }

    /// Queues a task in `project`, starts it and returns `(task, run)`.
    pub async fn running_in(&self, project: ProjectId, title: &str, key: &str) -> (String, String) {
        let task = self.queued_in(project, title).await;
        let (status, body) = self
            .write(
                &Self::uri(project, &format!("/tasks/{task}/start")),
                Some(key),
                json!({"expected_task_revision":2,"source_revision":REVISION}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "start {title}: {body}");
        let run = body["run"]["id"].as_str().expect("run id").to_owned();
        (task, run)
    }

    /// Queues a task on the main project, starts it and returns `(task, run)`.
    pub async fn running(&self, title: &str, key: &str) -> (String, String) {
        self.running_in(self.main, title, key).await
    }

    fn engine(&self) -> PgExecution {
        PgExecution::new(self.db.app.clone(), Arc::new(SystemClock))
    }

    /// Claims the ready step of `node` without committing it.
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

    /// Commits `result` for a claim taken earlier.
    pub async fn commit(&self, claim: Claim, result: StepResult) {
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

    /// Claims the ready step of `node` and commits `result`.
    pub async fn finish(&self, node: &str, result: StepResult) {
        let claim = self.claim(node).await;
        self.commit(claim, result).await;
    }

    /// Drives the run to the first gate: context, analysis, developer, qa, the join and the review.
    pub async fn advance_to_gate(&self) {
        for node in [
            "context",
            "analysis",
            "developer",
            "qa",
            "join_dev_qa",
            "oracle_review",
        ] {
            self.finish(node, StepResult::Succeeded).await;
        }
    }
}
