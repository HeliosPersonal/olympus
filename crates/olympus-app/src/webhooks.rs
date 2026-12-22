//! Port of the incoming webhook deliveries.

use async_trait::async_trait;

use crate::reads::ReadError;

/// Record of the deliveries already received.
#[async_trait]
pub trait WebhookLedger: Send + Sync {
    /// Stores a GitHub delivery. `true` when the delivery is new.
    async fn record_github(
        &self,
        delivery: &str,
        event: &str,
        payload_sha256: &[u8],
    ) -> Result<bool, ReadError>;
}
