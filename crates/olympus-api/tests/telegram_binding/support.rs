//! World for the Telegram binding cases: a fresh database, a manual clock, the use case over the
//! PostgreSQL adapter and the in-process router.

use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::Engine;
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::owner_channel::{
    BindingError, CommandDispatcher, InboundOutcome, TelegramBinding, UpdateHandler,
};
use olympus_domain::{
    clock::Clock,
    ids::MemberId,
    owner_channel::{InboundUpdate, Reply, link_code, link_code_hash},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::owner_channel::PgTelegramBinding;
use olympus_testkit::{
    ManualClock, TestDb,
    owner_channel::{TestSession, insert_owner, session_for, update_message},
};
use serde_json::Value;
use sqlx::Row;
use tower::ServiceExt;
use uuid::Uuid;

pub const ORIGIN: &str = "https://olympus.example.test";
const HOST: &str = "olympus.example.test";
pub const KEY: [u8; 32] = [7; 32];
pub const USER: i64 = 424_242;
pub const OTHER_USER: i64 = 515_151;

pub const BINDING_REQUESTED: &str = "Link requested. Open Olympus in your browser and confirm the Telegram link under Account → Telegram.";
pub const CODE_INVALID: &str =
    "This link code is not valid. Create a new code in Olympus under Account → Telegram.";
pub const PENDING_CONFIRMATION: &str =
    "Waiting for your confirmation in Olympus. Open Account → Telegram and confirm the link.";
pub const UNLINKED: &str = "Telegram link removed. Commands no longer work from this chat.";

pub async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .expect("deadline of 30 s exceeded")
}

#[derive(Default)]
pub struct CountingCommands {
    pub calls: AtomicUsize,
}

#[async_trait]
impl CommandDispatcher for CountingCommands {
    async fn dispatch(
        &self,
        _member: MemberId,
        _update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    }
}

pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub owner: MemberId,
    pub binding: Arc<PgTelegramBinding>,
    pub commands: Arc<CountingCommands>,
    pub handler: UpdateHandler,
}

pub async fn setup() -> World {
    let db = TestDb::fresh().await;
    let now = SystemClock.now().timestamp_micros();
    let clock = Arc::new(ManualClock::new(
        chrono::DateTime::from_timestamp_micros(now).expect("current time"),
    ));
    let owner = insert_owner(&db, "owner-sub").await;
    let binding = Arc::new(PgTelegramBinding::new(db.app.clone(), clock.clone()));
    let commands = Arc::new(CountingCommands::default());
    let handler = UpdateHandler {
        binding: binding.clone(),
        commands: commands.clone(),
    };
    World {
        db,
        clock,
        owner,
        binding,
        commands,
        handler,
    }
}

impl World {
    /// Issues a fresh code for the owner through the port.
    pub async fn issue(&self) -> String {
        let code = link_code(*Uuid::now_v7().as_bytes());
        within(self.binding.issue_code(self.owner, link_code_hash(&code)))
            .await
            .expect("issue code");
        code
    }

    pub async fn handle(&self, update: &InboundUpdate) -> InboundOutcome {
        within(self.handler.handle_update(update))
            .await
            .expect("handle update")
    }

    /// The update must produce exactly one message with `text` to its own chat.
    pub async fn expect_reply(&self, update: &InboundUpdate, text: &str) {
        let InboundOutcome::Handled(replies) = self.handle(update).await else {
            panic!("update {} was ignored, expected: {text}", update.update_id);
        };
        assert_eq!(replies, vec![Reply::send(update.chat_id, text.to_owned())]);
    }

    pub async fn expect_ignored(&self, update: &InboundUpdate) {
        assert!(
            matches!(self.handle(update).await, InboundOutcome::Ignored),
            "update {} ({:?}) was not ignored",
            update.update_id,
            update.text
        );
    }

    pub async fn start(&self, update_id: i64, user: i64, code: &str, text: &str) {
        let update = update_message(update_id, user, user, &format!("/start {code}"));
        self.expect_reply(&update, text).await;
    }

    pub async fn count(&self, table: &str) -> i64 {
        within(
            sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
                .fetch_one(&self.db.admin),
        )
        .await
        .expect("count rows")
    }

    /// `(used_at is set, superseded_at is set)` of the row holding `code`.
    pub async fn code_marks(&self, code: &str) -> (bool, bool) {
        let row = within(
            sqlx::query("SELECT used_at IS NOT NULL, superseded_at IS NOT NULL FROM olympus.telegram_link_code WHERE code_hash = $1")
                .bind(link_code_hash(code).to_vec())
                .fetch_one(&self.db.admin),
        )
        .await
        .expect("link code row");
        (row.get(0), row.get(1))
    }

    /// The whole binding row as JSON.
    pub async fn binding_row(&self, id: Uuid) -> Value {
        within(
            sqlx::query_scalar("SELECT to_jsonb(b) FROM olympus.telegram_binding b WHERE id = $1")
                .bind(id)
                .fetch_one(&self.db.admin),
        )
        .await
        .expect("binding row")
    }

    /// `(actor, payload)` of every audit event with this name, oldest first.
    pub async fn audits(&self, event: &str) -> Vec<(String, Value)> {
        within(
            sqlx::query(
                "SELECT actor, payload FROM olympus.audit_event WHERE event_name = $1 ORDER BY seq",
            )
            .bind(event)
            .fetch_all(&self.db.admin),
        )
        .await
        .expect("audit rows")
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect()
    }

    pub async fn owner_session(&self) -> TestSession {
        session_for(&self.db, self.owner, 0).await
    }

    /// One request through a router built over this world's database and clock.
    pub async fn request(
        &self,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<&Value>,
    ) -> (StatusCode, Value) {
        self.request_with_key(true, method, uri, headers, body)
            .await
    }

    pub async fn request_with_key(
        &self,
        with_key: bool,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<&Value>,
    ) -> (StatusCode, Value) {
        let key = base64::engine::general_purpose::STANDARD.encode(KEY);
        let config = AuthConfig::from_lookup(|name| match name {
            "OLYMPUS_ENV" => Some("development".into()),
            "OLYMPUS_PUBLIC_ORIGIN" => Some(ORIGIN.into()),
            "OLYMPUS_ALLOWED_HOSTS" => Some(HOST.into()),
            "OLYMPUS_OWNER_CHANNEL_KEY" => with_key.then(|| key.clone()),
            _ => None,
        })
        .expect("configuration");
        let app = build_router_with_auth(
            AppState::new(self.db.app.clone(), self.clock.clone()),
            config,
        );
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", HOST)
            .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
        let response = within(app.oneshot(request.body(body).expect("request must build")))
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

    /// A portal request with the session cookie, the origin and the CSRF token.
    pub async fn portal(
        &self,
        session: &TestSession,
        method: &str,
        uri: &str,
    ) -> (StatusCode, Value) {
        self.request(
            method,
            uri,
            &[
                ("cookie", &session.cookie),
                ("origin", ORIGIN),
                ("x-csrf-token", &session.csrf_token),
            ],
            None,
        )
        .await
    }
}
