//! PostgreSQL adapter of the webhook ledger.

use async_trait::async_trait;
use olympus_app::{
    reads::ReadError,
    webhooks::{GithubDelivery, WebhookLedger},
};
use olympus_domain::clock::SharedClock;
use sqlx::PgPool;

use crate::tools::pull_requests::apply_event;

/// Implements [`WebhookLedger`] on one pool.
pub struct PgWebhookLedger {
    pool: PgPool,
    clock: SharedClock,
}

impl PgWebhookLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

#[async_trait]
impl WebhookLedger for PgWebhookLedger {
    async fn receive_github(&self, delivery: &GithubDelivery<'_>) -> Result<bool, ReadError> {
        let mut tx = self.pool.begin().await.map_err(ReadError::new)?;
        let inserted = sqlx::query("INSERT INTO webhook_delivery(source,delivery_id,event,payload_sha256) VALUES ('github',$1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(delivery.id)
            .bind(delivery.event)
            .bind(delivery.payload_sha256)
            .execute(&mut *tx)
            .await
            .map_err(ReadError::new)?
            .rows_affected()
            == 1;
        if inserted && let Some(change) = delivery.change {
            apply_event(&mut tx, change, self.clock.now())
                .await
                .map_err(ReadError::new)?;
        }
        tx.commit().await.map_err(ReadError::new)?;
        Ok(inserted)
    }
}
