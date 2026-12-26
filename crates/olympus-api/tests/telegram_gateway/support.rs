//! World of the gateway cases: a fresh database, a manual clock, the router on a loopback port,
//! the real HTTP adapters, the fake Bot API and an owner with an active binding.
//!
//! Signatures that the card leaves open, fixed by these cases (all in
//! `olympus_app::owner_channel` unless named):
//! - `OwnerChannelApi`: `post_update(&InboundUpdate) -> Result<UpdateResult, OwnerChannelError>`,
//!   `claim(limit: i64, lease_ms: i64) -> Result<Vec<OutboxMessage>, OwnerChannelError>`,
//!   `report(OutboxId, DeliveryResult) -> Result<(), OwnerChannelError>`,
//!   `set_channel_state(ChannelChange) -> Result<bool, OwnerChannelError>`;
//!   `OwnerChannelError::Transport` is a unit variant.
//! - `Sleeper`: `async fn sleep(&self, duration: std::time::Duration)`.
//! - `GatewayConfig { poll_timeout_s: u64, outbox_interval: Duration, webhook_check: Duration }`.
//! - `Gateway::new(Arc<dyn BotApi>, Arc<dyn OwnerChannelApi>, Arc<dyn Sleeper>, SharedClock,
//!   GatewayConfig)`; every method takes `&self`; `run(shutdown: impl Future<Output = ()>)`.
//!   `poll_once` first runs the webhook check when none ran yet or `webhook_check` has passed on
//!   the clock.
//! - `olympus_integrations::telegram`: `TelegramSettings::from_lookup(|name| -> Option<String>)`,
//!   `HttpBotApi::new(&TelegramSettings)`, `HttpOwnerChannelApi::new(&TelegramSettings,
//!   SharedClock)`, each returning a `Result`.

use std::{
    future::Future,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use base64::Engine;
use chrono::DateTime;
use olympus_api::{
    app::{AppState, build_router_with_auth},
    auth::config::AuthConfig,
};
use olympus_app::owner_channel::{
    Gateway, GatewayConfig, OutboxMessage, OutboxProjector, OwnerChannelApi, OwnerChannelError,
    Sleeper, UpdateResult,
};
use olympus_domain::{
    clock::Clock,
    ids::MemberId,
    owner_channel::{ChannelChange, DeliveryResult, InboundUpdate, OutboxId},
};
use olympus_integrations::telegram::{HttpBotApi, HttpOwnerChannelApi, TelegramSettings};
use olympus_platform::clock::SystemClock;
use olympus_postgres::outbox::PgOutbox;
use olympus_testkit::{
    ManualClock, TestDb,
    owner_channel::{insert_owner, timeless_preferences},
    telegram::{FakeBotApi, SentMessage, seed},
};
use serde_json::Value;
use sqlx::Row;
use tokio::task::JoinSet;

pub const ORIGIN: &str = "https://olympus.example.test";
pub const KEY: [u8; 32] = [7; 32];
pub const USER: i64 = 424_242;

pub async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .expect("deadline of 30 s exceeded")
}

/// Waits until `done` holds.
pub async fn eventually(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("deadline: {what}"));
}

/// Records each sleep and moves the clock instead of waiting it out.
pub struct FakeSleeper {
    clock: Arc<ManualClock>,
    pub slept: Mutex<Vec<Duration>>,
}

#[async_trait]
impl Sleeper for FakeSleeper {
    async fn sleep(&self, duration: Duration) {
        self.slept.lock().expect("sleeps").push(duration);
        self.clock
            .advance(chrono::Duration::from_std(duration).expect("duration"));
        // Lets a loop around this sleeper yield to the other tasks.
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Where the next posted update is lost.
#[derive(Debug, Clone, Copy)]
pub enum Break {
    BeforePost,
    AfterPost,
}

/// The real adapter, failing once around `post_update`.
pub struct BreakingApi {
    inner: Arc<dyn OwnerChannelApi>,
    next: Mutex<Option<Break>>,
}

#[async_trait]
impl OwnerChannelApi for BreakingApi {
    async fn post_update(&self, update: &InboundUpdate) -> Result<UpdateResult, OwnerChannelError> {
        let fault = self.next.lock().expect("fault").take();
        match fault {
            Some(Break::BeforePost) => Err(OwnerChannelError::Transport),
            Some(Break::AfterPost) => {
                self.inner.post_update(update).await?;
                Err(OwnerChannelError::Transport)
            }
            None => self.inner.post_update(update).await,
        }
    }
    async fn claim(
        &self,
        limit: i64,
        lease_ms: i64,
    ) -> Result<Vec<OutboxMessage>, OwnerChannelError> {
        self.inner.claim(limit, lease_ms).await
    }
    async fn report(&self, id: OutboxId, result: DeliveryResult) -> Result<(), OwnerChannelError> {
        self.inner.report(id, result).await
    }
    async fn set_channel_state(&self, change: ChannelChange) -> Result<bool, OwnerChannelError> {
        self.inner.set_channel_state(change).await
    }
}

pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub owner: MemberId,
    pub fake: FakeBotApi,
    pub api_url: String,
    pub sleeper: Arc<FakeSleeper>,
    pub gateway: Gateway,
    outbox: PgOutbox,
    /// Aborted when the world is dropped.
    _server: JoinSet<()>,
}

pub async fn setup() -> World {
    let db = TestDb::fresh().await;
    let now = SystemClock.now().timestamp_micros();
    let clock = Arc::new(ManualClock::new(
        DateTime::from_timestamp_micros(now).expect("current time"),
    ));
    let owner = insert_owner(&db, "owner-sub").await;
    seed::bind(&db, owner, USER, clock.now()).await;
    timeless_preferences(&db, owner).await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind a loopback port");
    let address = listener.local_addr().expect("bound address");
    let config = AuthConfig::from_lookup(|name| match name {
        "OLYMPUS_ENV" => Some("development".into()),
        "OLYMPUS_PUBLIC_ORIGIN" => Some(ORIGIN.into()),
        "OLYMPUS_ALLOWED_HOSTS" => Some(address.to_string()),
        "OLYMPUS_OWNER_CHANNEL_KEY" => Some(encoded_key()),
        _ => None,
    })
    .expect("configuration");
    let app = build_router_with_auth(AppState::new(db.app.clone(), clock.clone()), config);
    let mut server = JoinSet::new();
    server.spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("serve the API");
    });
    let fake = FakeBotApi::start().await;
    let api_url = format!("http://{address}");
    let sleeper = Arc::new(FakeSleeper {
        clock: clock.clone(),
        slept: Mutex::new(Vec::new()),
    });
    let gateway = gateway(&fake, &api_url, &sleeper, &clock, None);
    let outbox = PgOutbox::new(db.app.clone(), clock.clone());
    World {
        db,
        clock,
        owner,
        fake,
        api_url,
        sleeper,
        gateway,
        outbox,
        _server: server,
    }
}

fn encoded_key() -> String {
    base64::engine::general_purpose::STANDARD.encode(KEY)
}

/// A gateway built from settings alone: no pool and no database URL.
fn gateway(
    fake: &FakeBotApi,
    api_url: &str,
    sleeper: &Arc<FakeSleeper>,
    clock: &Arc<ManualClock>,
    fault: Option<Break>,
) -> Gateway {
    let settings = TelegramSettings::from_lookup(|name| match name {
        "OLYMPUS_TELEGRAM_BOT_TOKEN" => Some(FakeBotApi::TOKEN.into()),
        "OLYMPUS_API_URL" => Some(api_url.into()),
        "OLYMPUS_OWNER_CHANNEL_KEY" => Some(encoded_key()),
        "OLYMPUS_TELEGRAM_API_BASE" => Some(fake.base_url().into()),
        _ => None,
    })
    .expect("gateway settings");
    let bot = Arc::new(HttpBotApi::new(&settings).expect("bot adapter"));
    let api: Arc<dyn OwnerChannelApi> =
        Arc::new(HttpOwnerChannelApi::new(&settings, clock.clone()).expect("API adapter"));
    let api = Arc::new(BreakingApi {
        inner: api,
        next: Mutex::new(fault),
    });
    Gateway::new(
        bot,
        api,
        sleeper.clone(),
        clock.clone(),
        GatewayConfig {
            poll_timeout_s: 1,
            outbox_interval: Duration::from_millis(200),
            webhook_check: Duration::from_secs(300),
        },
    )
}

impl World {
    /// Another process: empty memory, optionally losing its first posted update.
    pub fn new_gateway(&self, fault: Option<Break>) -> Gateway {
        gateway(&self.fake, &self.api_url, &self.sleeper, &self.clock, fault)
    }

    pub async fn project(&self) {
        within(self.outbox.project()).await.expect("project");
    }

    pub async fn poll(&self) {
        let _ = within(self.gateway.poll_once()).await;
    }

    pub async fn drain(&self) {
        let _ = within(self.gateway.drain_once()).await;
    }

    pub async fn cycle(&self) {
        self.project().await;
        self.poll().await;
        self.drain().await;
        self.clock.advance(chrono::Duration::seconds(1));
    }

    pub fn slept(&self) -> Vec<Duration> {
        self.sleeper.slept.lock().expect("sleeps").clone()
    }

    /// A run of a new project waiting on the human node `ask`.
    pub async fn waiting_step(&self, title: &str) -> (seed::Run, uuid::Uuid) {
        let project = seed::project(&self.db, &self.clock).await;
        let at = self.clock.now();
        let run = seed::run(&self.db, project, title, "running", None, at).await;
        let step = seed::step(&self.db, &run, "ask", "human", "waiting", at).await;
        (run, step)
    }

    pub fn notices(&self, start: &str) -> Vec<SentMessage> {
        self.fake
            .messages()
            .into_iter()
            .filter(|m| m.text.starts_with(start))
            .collect()
    }

    pub async fn count(&self, sql: &str) -> i64 {
        within(sqlx::query_scalar(sql).fetch_one(&self.db.admin))
            .await
            .expect(sql)
    }

    pub async fn revocations(&self) -> i64 {
        self.count("SELECT count(*) FROM olympus.audit_event WHERE event_name = 'telegram.binding.revoked'")
            .await
    }

    pub async fn active_bindings(&self) -> i64 {
        self.count("SELECT count(*) FROM olympus.telegram_binding WHERE state = 'active'")
            .await
    }

    /// `(state, reason, detail)` of the channel.
    pub async fn channel(&self) -> (String, Option<String>, Option<String>) {
        let row = within(
            sqlx::query("SELECT state, reason, detail FROM olympus.telegram_channel_state")
                .fetch_one(&self.db.admin),
        )
        .await
        .expect("channel state");
        (row.get(0), row.get(1), row.get(2))
    }

    pub async fn outbox_json(&self) -> Vec<Value> {
        within(
            sqlx::query_scalar("SELECT to_jsonb(o) FROM olympus.outbox o ORDER BY created_at, id")
                .fetch_all(&self.db.admin),
        )
        .await
        .expect("outbox rows")
    }
}
