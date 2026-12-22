//! PostgreSQL adapter of the webhook ledger.

use async_trait::async_trait;
use olympus_app::{reads::ReadError, webhooks::WebhookLedger};
use sqlx::PgPool;

/// Implements [`WebhookLedger`] on one pool.
pub struct PgWebhookLedger {
    pool: PgPool,
}

impl PgWebhookLedger {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl WebhookLedger for PgWebhookLedger {
    async fn record_github(
        &self,
        delivery: &str,
        event: &str,
        payload_sha256: &[u8],
    ) -> Result<bool, ReadError> {
        let inserted = sqlx::query("INSERT INTO webhook_delivery(source,delivery_id,event,payload_sha256) VALUES ('github',$1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(delivery)
            .bind(event)
            .bind(payload_sha256)
            .execute(&self.pool)
            .await
            .map_err(ReadError::new)?;
        Ok(inserted.rows_affected() == 1)
    }
}
