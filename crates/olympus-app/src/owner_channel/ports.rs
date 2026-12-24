//! Port of the Telegram binding.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::actor::Actor,
    ids::MemberId,
    owner_channel::{BindingId, BindingState, BindingView, ChannelState, RevokeSource},
};

/// Failure of the binding port.
#[derive(Debug, thiserror::Error)]
pub enum BindingError {
    #[error("binding not found")]
    NotFound,
    #[error("binding is not pending")]
    NotPending,
    #[error("binding is already revoked")]
    AlreadyRevoked,
    /// The message is the adapter error's own.
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
}

/// The pending or active binding of one Telegram user and chat.
#[derive(Debug, Clone)]
pub struct LiveBinding {
    pub id: BindingId,
    pub member_id: MemberId,
    pub state: BindingState,
    pub member_is_active_owner: bool,
}

/// A `/start <code>` to redeem.
#[derive(Debug, Clone)]
pub struct Redeem {
    pub code_hash: [u8; 32],
    pub telegram_user_id: i64,
    pub chat_id: i64,
    pub telegram_name: String,
    pub update_id: i64,
}

/// The one Telegram binding of the installation; each write is one transaction with its audit
/// event.
#[async_trait]
pub trait TelegramBinding: Send + Sync {
    /// Stores a code, supersedes the member's unused codes and returns `expires_at`.
    async fn issue_code(
        &self,
        owner: MemberId,
        code_hash: [u8; 32],
    ) -> Result<DateTime<Utc>, BindingError>;
    /// Creates a pending binding; `false` for every refusal.
    async fn redeem(&self, redeem: &Redeem) -> Result<bool, BindingError>;
    async fn live_binding(
        &self,
        telegram_user_id: i64,
        chat_id: i64,
    ) -> Result<Option<LiveBinding>, BindingError>;
    /// The live binding, else the most recently revoked one.
    async fn current(&self) -> Result<Option<BindingView>, BindingError>;
    async fn channel_state(&self) -> Result<ChannelState, BindingError>;
    /// Pending to active.
    async fn confirm(&self, owner: MemberId, id: BindingId) -> Result<BindingView, BindingError>;
    /// Pending or active to revoked.
    async fn revoke(
        &self,
        actor: &Actor,
        id: BindingId,
        source: RevokeSource,
    ) -> Result<BindingView, BindingError>;
}
