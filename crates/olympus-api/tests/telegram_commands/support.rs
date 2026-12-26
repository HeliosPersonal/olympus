//! World of the command cases: a fresh database, a manual clock, the in-process router and an
//! owner with an active binding.

use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::Engine;
use chrono::{DateTime, Utc};
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::owner_channel::{UpdateOutcome, UpdateResult};
use olympus_domain::{
    clock::Clock,
    ids::MemberId,
    owner_channel::{InboundUpdate, Reply, ReplyButton, token::mint_owner_channel_token},
};
use olympus_platform::clock::SystemClock;
use olympus_testkit::{
    ManualClock, TestDb,
    owner_channel::{TestSession, insert_owner, update_callback, update_message},
    telegram::seed,
};
use serde_json::Value;
use uuid::Uuid;

pub const ORIGIN: &str = "https://olympus.example.test";
const HOST: &str = "olympus.example.test";
const KEY: [u8; 32] = [7; 32];
pub const USER: i64 = 424_242;
/// The message whose buttons are pressed.
pub const PRESSED: i64 = 900;

pub async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .expect("deadline of 30 s exceeded")
}

pub fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("timestamp")
}

pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub owner: MemberId,
    app: Router,
    next_update: AtomicI64,
}

pub async fn setup() -> World {
    let now = SystemClock.now().timestamp_micros();
    setup_at(DateTime::from_timestamp_micros(now).expect("current time")).await
}

pub async fn setup_at(now: DateTime<Utc>) -> World {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(now));
    let owner = insert_owner(&db, "owner-sub").await;
    seed::bind(&db, owner, USER, now).await;
    let app = router(&db, clock.clone());
    World {
        db,
        clock,
        owner,
        app,
        next_update: AtomicI64::new(1),
    }
}

fn router(db: &TestDb, clock: Arc<ManualClock>) -> Router {
    let key = base64::engine::general_purpose::STANDARD.encode(KEY);
    let config = AuthConfig::from_lookup(|name| match name {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some(ORIGIN.into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some(HOST.into()),
        "OLYMPUS_OWNER_CHANNEL_KEY" => Some(key.clone()),
        _ => None,
    })
    .expect("configuration");
    build_router_with_auth(AppState::new(db.app.clone(), clock), config)
}

impl World {
    /// Replaces the router, and with it the in-memory rate limit buckets.
    #[allow(dead_code)]
    pub fn fresh_app(&mut self) {
        self.app = router(&self.db, self.clock.clone());
    }

    async fn call(&self, request: Request<Body>) -> (StatusCode, Value) {
        use tower::ServiceExt;
        let response = within(self.app.clone().oneshot(request))
            .await
            .expect("router must respond");
        let status = response.status();
        let bytes = within(to_bytes(response.into_body(), usize::MAX))
            .await
            .expect("response body");
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// A gateway request with a fresh owner-channel token.
    pub async fn gateway(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        let token =
            mint_owner_channel_token(&KEY, self.clock.now() + chrono::Duration::seconds(60));
        let request = Request::post(uri)
            .header("host", HOST)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(body.to_string()))
            .expect("request");
        self.call(request).await
    }

    pub async fn portal(
        &self,
        session: &TestSession,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", HOST)
            .header("content-type", "application/json")
            .header("cookie", &session.cookie)
            .header("origin", ORIGIN)
            .header("x-csrf-token", &session.csrf_token)
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .expect("request");
        self.call(request).await
    }

    async fn post(&self, update: InboundUpdate) -> Vec<Reply> {
        let body = serde_json::to_value(&update).expect("update");
        let (status, value) = self.gateway("/api/v1/owner-channel/updates", body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let result: UpdateResult = serde_json::from_value(value).expect("update result");
        assert_eq!(result.outcome, UpdateOutcome::Handled);
        result.replies
    }

    pub fn update_id(&self) -> i64 {
        self.next_update.fetch_add(1, Ordering::SeqCst)
    }

    pub async fn send(&self, text: &str) -> Vec<Reply> {
        self.post(update_message(self.update_id(), USER, USER, text))
            .await
    }

    /// The single text of the reply to a command.
    pub async fn ask(&self, text: &str) -> String {
        let replies = self.send(text).await;
        assert_eq!(replies.len(), 1, "{replies:?}");
        texts(&replies).remove(0)
    }

    /// Presses a button; exactly one `AnswerCallback` must come back.
    pub async fn press(&self, data: &str) -> Vec<Reply> {
        let id = self.update_id();
        let replies = self
            .post(update_callback(id, USER, USER, PRESSED, data))
            .await;
        let answers = replies
            .iter()
            .filter(|r| matches!(r, Reply::AnswerCallback { .. }))
            .count();
        assert_eq!(answers, 1, "{replies:?}");
        replies
    }

    pub async fn project(&self) -> seed::Project {
        within(seed::project(&self.db, &self.clock)).await
    }

    /// A run of a new project whose task has the key `key`.
    pub async fn run(
        &self,
        key: &str,
        title: &str,
        status: &str,
        reason: Option<&str>,
    ) -> seed::Run {
        let project = self.project().await;
        let now = self.clock.now();
        let mut run = seed::run(&self.db, project, title, status, reason, now).await;
        self.exec(&format!(
            "UPDATE olympus.task SET task_key = '{key}' WHERE id = (SELECT task_id FROM olympus.run WHERE id = '{}')",
            run.id
        ))
        .await;
        key.clone_into(&mut run.task_key);
        run
    }

    pub async fn step(&self, run: &seed::Run, node: &str, kind: &str, status: &str) -> Uuid {
        within(seed::step(
            &self.db,
            run,
            node,
            kind,
            status,
            self.clock.now(),
        ))
        .await
    }

    pub async fn exec(&self, sql: &str) {
        within(sqlx::query(sql).execute(&self.db.admin))
            .await
            .expect(sql);
    }

    pub async fn count(&self, sql: &str) -> i64 {
        within(sqlx::query_scalar(sql).fetch_one(&self.db.admin))
            .await
            .expect(sql)
    }

    pub async fn json(&self, sql: &str) -> Vec<Value> {
        within(sqlx::query_scalar(sql).fetch_all(&self.db.admin))
            .await
            .expect(sql)
    }

    pub async fn run_state(&self, run: Uuid) -> (String, Option<String>) {
        within(
            sqlx::query_as("SELECT status::text, status_reason FROM olympus.run WHERE id = $1")
                .bind(run)
                .fetch_one(&self.db.admin),
        )
        .await
        .expect("run state")
    }

    pub async fn set_cap(&self, cap: i32) {
        self.exec(&format!(
            "UPDATE olympus.capacity SET max_active = {cap} WHERE scope = 'agent_jobs'"
        ))
        .await;
    }

    pub async fn cap(&self) -> i64 {
        self.count("SELECT max_active::bigint FROM olympus.capacity WHERE scope = 'agent_jobs'")
            .await
    }
}

/// The texts of every reply that carries one.
pub fn texts(replies: &[Reply]) -> Vec<String> {
    replies
        .iter()
        .filter_map(|reply| match reply {
            Reply::Send { text, .. } | Reply::Edit { text, .. } => Some(text.clone()),
            Reply::AnswerCallback { text, .. } => text.clone(),
        })
        .collect()
}

pub fn assert_says(replies: &[Reply], expected: &str) {
    assert!(
        texts(replies).iter().any(|text| text == expected),
        "expected {expected:?} in {replies:?}"
    );
}

pub fn buttons(replies: &[Reply]) -> Vec<ReplyButton> {
    replies
        .iter()
        .flat_map(|reply| match reply {
            Reply::Send { buttons, .. } | Reply::Edit { buttons, .. } => buttons.concat(),
            Reply::AnswerCallback { .. } => Vec::new(),
        })
        .collect()
}

/// The callback data of the button labelled `label`.
pub fn data(replies: &[Reply], label: &str) -> String {
    buttons(replies)
        .into_iter()
        .find_map(|button| match button {
            ReplyButton::Callback { text, data } if text == label => Some(data),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no button {label:?} in {replies:?}"))
}
