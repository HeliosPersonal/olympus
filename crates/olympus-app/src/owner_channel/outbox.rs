//! Ports of the outbox of owner notifications.

use async_trait::async_trait;
use olympus_domain::{
    ids::MemberId,
    owner_channel::{ChannelChange, DeliveryResult, Locale, Notice, OutboxId},
};

#[derive(Debug, thiserror::Error)]
pub enum OutboxError {
    #[error("outbox row not found")]
    NotFound,
    #[error("invalid {0}")]
    InvalidArgument(&'static str),
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
}

/// One leased outbox row.
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: OutboxId,
    /// `high` or `low`.
    pub priority: String,
    pub notice: Notice,
    /// The owner's language.
    pub locale: Locale,
    pub chat_id: i64,
    /// The bound member.
    pub member_id: MemberId,
    /// The messages to edit; empty for a new message.
    pub edit_message_ids: Vec<i64>,
    /// The node of the step of a production decision.
    pub node_key: Option<String>,
}

/// Fills the outbox from execution state.
#[async_trait]
pub trait OutboxProjector: Send + Sync {
    /// Returns the number of inserted rows.
    async fn project(&self) -> Result<usize, OutboxError>;
}

/// Delivery state of the outbox; each write is one transaction.
#[async_trait]
pub trait OwnerOutbox: Send + Sync {
    /// Leases up to `limit` (1..=20) due rows for `lease_ms` (5 000..=120 000).
    async fn claim(&self, limit: i64, lease_ms: i64) -> Result<Vec<Claimed>, OutboxError>;
    async fn report(&self, id: OutboxId, result: DeliveryResult) -> Result<(), OutboxError>;
    /// Whether the state changed. An unavailable channel stays unavailable.
    async fn set_channel_state(&self, change: ChannelChange) -> Result<bool, OutboxError>;
    /// The owner wrote, so a channel that the owner blocked works again.
    async fn owner_reachable(&self) -> Result<(), OutboxError>;
    async fn seen_update(&self, update_id: i64) -> Result<bool, OutboxError>;
    async fn record_update(&self, update_id: i64) -> Result<(), OutboxError>;
}
