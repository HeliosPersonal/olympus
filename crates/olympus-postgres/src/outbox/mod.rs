//! PostgreSQL adapter of the outbox of owner notifications.

mod deliver;
mod digest;
mod project;
mod reminders;

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use olympus_app::owner_channel::{OutboxError, RunUsage};
use olympus_domain::{
    clock::{Clock, SharedClock},
    domain::actor::Actor,
    owner_channel::{ChannelChange, ChannelHealth, ChannelReason, Notice},
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row};

use crate::{
    ids::new_id,
    owner_channel::PgRunUsage,
    storage::audit::{NewAudit, append},
};

/// How long an update id stays known. Telegram keeps updates for 24 h.
const UPDATE_MEMORY_HOURS: i64 = 48;

/// Implements the outbox ports on one pool.
pub struct PgOutbox {
    pool: PgPool,
    clock: SharedClock,
    usage: Arc<dyn RunUsage>,
}

impl PgOutbox {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        let usage = Arc::new(PgRunUsage::new(pool.clone()));
        Self { pool, clock, usage }
    }

    /// Replaces the source of the digest's usage figure.
    #[must_use]
    pub fn with_usage(mut self, usage: Arc<dyn RunUsage>) -> Self {
        self.usage = usage;
        self
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> OutboxError {
    OutboxError::Other(Box::new(error))
}

/// One row to add to the outbox.
pub struct NewOutbox {
    pub notice: Notice,
    /// `high` or `low`.
    pub priority: &'static str,
    pub dedupe_key: String,
    pub decision_key: Option<String>,
}

/// Adds a due row; `false` when its dedupe key or open decision already has one.
pub async fn enqueue(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    row: &NewOutbox,
) -> Result<bool, OutboxError> {
    let payload = serde_json::to_value(&row.notice).map_err(other)?;
    let inserted = sqlx::query("INSERT INTO outbox (id, project_id, kind, priority, dedupe_key, decision_key, payload, created_at, due_at, available_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $8) ON CONFLICT DO NOTHING")
        .bind(new_id())
        .bind(row.notice.project_id.map(|id| id.as_uuid()))
        .bind(row.notice.kind.as_str())
        .bind(row.priority)
        .bind(&row.dedupe_key)
        .bind(&row.decision_key)
        .bind(payload)
        .bind(clock.now())
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(inserted.rows_affected() == 1)
}

/// Writes the channel state and its audit event, only on a change. An unavailable channel
/// changes only when `clear_unavailable` is set.
async fn write_channel_state(
    conn: &mut PgConnection,
    change: &ChannelChange,
    clear_unavailable: bool,
    now: DateTime<Utc>,
) -> Result<bool, OutboxError> {
    let current = sqlx::query("SELECT state, reason, detail FROM telegram_channel_state WHERE scope = 'telegram' FOR UPDATE")
        .fetch_one(&mut *conn)
        .await
        .map_err(other)?;
    let state: String = current.try_get("state").map_err(other)?;
    let reason: Option<String> = current.try_get("reason").map_err(other)?;
    let detail: Option<String> = current.try_get("detail").map_err(other)?;
    let next_reason = change.reason.map(ChannelReason::as_str);
    let held = state == ChannelHealth::Unavailable.as_str()
        && change.state != ChannelHealth::Unavailable
        && !clear_unavailable;
    let same = state == change.state.as_str()
        && reason.as_deref() == next_reason
        && detail == change.detail;
    if held || same {
        return Ok(false);
    }
    sqlx::query("UPDATE telegram_channel_state SET state = $1, reason = $2, detail = $3, updated_at = $4 WHERE scope = 'telegram'")
        .bind(change.state.as_str())
        .bind(next_reason)
        .bind(&change.detail)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    let event = NewAudit {
        project_id: None,
        actor: Actor::Machine("owner-channel".to_owned()),
        event_name: "telegram.channel.state_changed",
        payload: json!({
            "schema_version": 1,
            "state": change.state.as_str(),
            "reason": next_reason,
            "detail": change.detail,
        }),
        occurred_at: now,
    };
    append(conn, &event).await.map_err(other)?;
    Ok(true)
}

impl PgOutbox {
    async fn change_channel(&self, change: ChannelChange) -> Result<bool, OutboxError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let changed = write_channel_state(&mut tx, &change, false, self.clock.now()).await?;
        tx.commit().await.map_err(other)?;
        Ok(changed)
    }

    async fn clear_blocked(&self) -> Result<(), OutboxError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let blocked: bool = sqlx::query_scalar("SELECT state = 'unavailable' AND reason = 'blocked_by_user' FROM telegram_channel_state WHERE scope = 'telegram' AND state = 'unavailable' FOR UPDATE")
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?
            .unwrap_or(false);
        if blocked {
            let change = ChannelChange {
                state: ChannelHealth::Ok,
                reason: None,
                detail: None,
            };
            write_channel_state(&mut tx, &change, true, self.clock.now()).await?;
        }
        tx.commit().await.map_err(other)
    }

    async fn update_known(&self, update_id: i64) -> Result<bool, OutboxError> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM telegram_update WHERE update_id = $1 AND processed_at > $2)")
            .bind(update_id)
            .bind(self.clock.now() - Duration::hours(UPDATE_MEMORY_HOURS))
            .fetch_one(&self.pool)
            .await
            .map_err(other)
    }

    async fn remember_update(&self, update_id: i64) -> Result<(), OutboxError> {
        sqlx::query("INSERT INTO telegram_update (update_id, processed_at) VALUES ($1, $2) ON CONFLICT (update_id) DO UPDATE SET processed_at = excluded.processed_at")
            .bind(update_id)
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(other)?;
        Ok(())
    }
}
