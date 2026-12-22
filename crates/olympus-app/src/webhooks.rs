//! Port of the incoming webhook deliveries.

use async_trait::async_trait;
use olympus_domain::tools::GithubEvent;

use crate::reads::ReadError;

/// A verified GitHub delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GithubDelivery<'a> {
    pub id: &'a str,
    pub event: &'a str,
    pub payload_sha256: &'a [u8],
    /// What it says about a pull request, when it says anything.
    pub change: Option<&'a GithubEvent>,
}

/// Record of the deliveries already received.
#[async_trait]
pub trait WebhookLedger: Send + Sync {
    /// Stores a delivery and, only for a new one, applies its change to the pull request rows.
    /// `true` when the delivery is new.
    async fn receive_github(&self, delivery: &GithubDelivery<'_>) -> Result<bool, ReadError>;
}
