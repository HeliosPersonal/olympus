//! Ports of the gateway process: the Bot API, the Olympus API and sleeping.

use std::time::Duration;

use async_trait::async_trait;
use olympus_domain::owner_channel::{
    ChannelChange, DeliveryResult, InboundUpdate, OutboxId, Reply, ReplyButton,
};
use serde::{Deserialize, Serialize};

/// Failure of a Bot API call. It holds no request URL, which contains the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BotError {
    #[error("Telegram asks to retry after {0} s")]
    RetryAfter(u64),
    #[error("the bot is blocked by the user")]
    Forbidden,
    #[error("another poller is running")]
    Conflict,
    #[error("Telegram refused the request")]
    BadRequest,
    #[error("the message already says this")]
    NotModified,
    #[error("Telegram answered {0}")]
    Server(u16),
    #[error("Telegram was not reached")]
    Transport,
}

/// One update of `getUpdates`; `inbound` is `None` for a kind that is not handled.
#[derive(Debug, Clone)]
pub struct Polled {
    pub update_id: i64,
    pub inbound: Option<InboundUpdate>,
}

#[async_trait]
pub trait BotApi: Send + Sync {
    async fn get_updates(
        &self,
        offset: Option<i64>,
        timeout_s: u64,
    ) -> Result<Vec<Polled>, BotError>;
    /// Returns the message id.
    async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        buttons: &[Vec<ReplyButton>],
    ) -> Result<i64, BotError>;
    async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        buttons: &[Vec<ReplyButton>],
    ) -> Result<(), BotError>;
    async fn answer_callback_query(
        &self,
        callback_query_id: &str,
        text: Option<&str>,
        show_alert: bool,
    ) -> Result<(), BotError>;
    /// The webhook URL, empty without one.
    async fn webhook_url(&self) -> Result<String, BotError>;
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOutcome {
    Handled,
    Ignored,
    Duplicate,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct UpdateResult {
    pub update_id: i64,
    pub outcome: UpdateOutcome,
    pub replies: Vec<Reply>,
}

/// The operations of one claimed outbox row.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct OutboxMessage {
    pub outbox_id: OutboxId,
    pub ops: Vec<Reply>,
}

#[derive(Debug, thiserror::Error)]
pub enum OwnerChannelError {
    #[error("the Olympus API was not reached")]
    Transport,
    #[error("the Olympus API answered {0}")]
    Status(u16),
    #[error("the answer of the Olympus API cannot be read")]
    Unreadable,
}

#[async_trait]
pub trait OwnerChannelApi: Send + Sync {
    async fn post_update(&self, update: &InboundUpdate) -> Result<UpdateResult, OwnerChannelError>;
    async fn claim(
        &self,
        limit: i64,
        lease_ms: i64,
    ) -> Result<Vec<OutboxMessage>, OwnerChannelError>;
    async fn report(&self, id: OutboxId, result: DeliveryResult) -> Result<(), OwnerChannelError>;
    async fn set_channel_state(&self, change: ChannelChange) -> Result<bool, OwnerChannelError>;
}

#[async_trait]
pub trait Sleeper: Send + Sync {
    async fn sleep(&self, duration: Duration);
}

/// Sleeps on the runtime's timer.
pub struct TokioSleeper;

#[async_trait]
impl Sleeper for TokioSleeper {
    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}
