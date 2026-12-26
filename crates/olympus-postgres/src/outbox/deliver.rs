//! Leases outbox rows to the gateway and takes its reports.

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, Utc};
use olympus_app::owner_channel::{Claimed, OutboxError, OwnerOutbox};
use olympus_domain::{
    ids::MemberId,
    owner_channel::{
        ChannelChange, ChannelHealth, ChannelReason, DeliveryResult, Notice, NoticeKind, OutboxId,
        SentRef, in_quiet_hours,
    },
};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use super::{PgOutbox, other, write_channel_state};
use crate::{ids::new_id, owner_channel::preferences};

const MAX_ATTEMPTS: i32 = 10;
const MAX_BACKOFF_SECS: i64 = 300;
const MAX_RETRY_AFTER_SECS: u64 = 86_400;

/// Ends a row without sending it.
async fn suppress(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), OutboxError> {
    sqlx::query("UPDATE outbox SET state = 'suppressed', delivered_at = $2, claimed_until = NULL WHERE id = $1")
        .bind(id)
        .bind(now)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

/// The node of the step that a production decision waits on.
async fn approval_node(
    conn: &mut PgConnection,
    notice: &Notice,
) -> Result<Option<String>, OutboxError> {
    let step = notice
        .item_id
        .as_deref()
        .filter(|_| {
            matches!(
                notice.kind,
                NoticeKind::ProductionDecision | NoticeKind::RollbackDecision
            )
        })
        .and_then(|item| item.strip_prefix("step:"))
        .and_then(|id| id.parse::<Uuid>().ok());
    let Some(step) = step else {
        return Ok(None);
    };
    sqlx::query_scalar("SELECT node_key FROM olympus.step WHERE id = $1")
        .bind(step)
        .fetch_optional(conn)
        .await
        .map_err(other)
}

/// The row that a report is about.
struct Reported {
    id: Uuid,
    decision_key: Option<String>,
    attempts: i32,
    pending: bool,
    /// The decision of a row that is not itself a resolution is already over.
    stale: bool,
}

async fn delivered(
    conn: &mut PgConnection,
    row: &Reported,
    resolution: bool,
    sent: &[SentRef],
    now: DateTime<Utc>,
) -> Result<(), OutboxError> {
    sqlx::query("UPDATE outbox SET state = 'delivered', delivered_at = $2, claimed_until = NULL WHERE id = $1")
        .bind(row.id)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(other)?;
    for message in sent {
        sqlx::query("INSERT INTO telegram_message (id, outbox_id, decision_key, chat_id, message_id, created_at) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (chat_id, message_id) DO NOTHING")
            .bind(new_id())
            .bind(row.id)
            .bind(&row.decision_key)
            .bind(message.chat_id)
            .bind(message.message_id)
            .bind(now)
            .execute(&mut *conn)
            .await
            .map_err(other)?;
    }
    if resolution {
        sqlx::query("UPDATE telegram_message m SET resolved_at = $2 FROM outbox o WHERE o.id = m.outbox_id AND o.resolved_at IS NOT NULL AND m.decision_key = $1 AND m.resolved_at IS NULL")
            .bind(&row.decision_key)
            .bind(now)
            .execute(conn)
            .await
            .map_err(other)?;
    }
    Ok(())
}

async fn postpone(
    conn: &mut PgConnection,
    row: &Reported,
    delay: Duration,
    error: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), OutboxError> {
    if !row.pending {
        return Ok(());
    }
    if row.stale {
        return suppress(conn, row.id, now).await;
    }
    let attempts = row.attempts + 1;
    let failed = error.is_some() && attempts >= MAX_ATTEMPTS;
    sqlx::query("UPDATE outbox SET attempts = $2, last_error = coalesce($3, last_error), available_at = $4, state = $5, claimed_until = NULL WHERE id = $1")
        .bind(row.id)
        .bind(attempts)
        .bind(error)
        .bind(now + delay)
        .bind(if failed { "failed" } else { "pending" })
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

#[async_trait]
impl OwnerOutbox for PgOutbox {
    async fn claim(&self, limit: i64, lease_ms: i64) -> Result<Vec<Claimed>, OutboxError> {
        if !(1..=20).contains(&limit) {
            return Err(OutboxError::InvalidArgument("limit"));
        }
        if !(5_000..=120_000).contains(&lease_ms) {
            return Err(OutboxError::InvalidArgument("lease_ms"));
        }
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let bound: Option<(i64, Uuid)> = sqlx::query_as(
            "SELECT chat_id, member_id FROM telegram_binding WHERE state = 'active'",
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(other)?;
        let Some((chat_id, member)) = bound else {
            sqlx::query("UPDATE outbox SET state = 'suppressed', delivered_at = $1, resolved_at = coalesce(resolved_at, $1), claimed_until = NULL WHERE state = 'pending'")
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(other)?;
            tx.commit().await.map_err(other)?;
            return Ok(Vec::new());
        };
        let unavailable: bool = sqlx::query_scalar(
            "SELECT state = 'unavailable' FROM telegram_channel_state WHERE scope = 'telegram'",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(other)?;
        if unavailable {
            return Ok(Vec::new());
        }
        let preferences = preferences::load(&mut tx, MemberId::from_uuid(member))
            .await
            .map_err(other)?;
        let local: NaiveTime = sqlx::query_scalar("SELECT ($1::timestamptz AT TIME ZONE $2)::time")
            .bind(now)
            .bind(&preferences.timezone)
            .fetch_one(&mut *tx)
            .await
            .map_err(other)?;
        let quiet = in_quiet_hours(local, preferences.quiet_start, preferences.quiet_end);
        let rows = sqlx::query("SELECT o.id, o.priority, o.payload, o.decision_key FROM outbox o WHERE o.state = 'pending' AND o.available_at <= $1 AND (o.claimed_until IS NULL OR o.claimed_until <= $1) AND NOT (o.kind = 'decision_resolved' AND EXISTS (SELECT 1 FROM outbox p WHERE p.decision_key = o.decision_key AND p.id <> o.id AND p.state = 'pending' AND p.resolved_at IS NOT NULL AND p.created_at <= o.created_at)) AND NOT ($3 AND o.priority = 'low' AND o.kind <> 'incident') ORDER BY (o.priority = 'high') DESC, o.created_at, o.id LIMIT $2 FOR UPDATE OF o SKIP LOCKED")
            .bind(now)
            .bind(limit)
            .bind(quiet)
            .fetch_all(&mut *tx)
            .await
            .map_err(other)?;
        let mut claimed = Vec::new();
        for row in rows {
            let id: Uuid = row.try_get("id").map_err(other)?;
            let notice: Notice =
                serde_json::from_value(row.try_get("payload").map_err(other)?).map_err(other)?;
            let mut edit_message_ids = Vec::new();
            if notice.kind == NoticeKind::DecisionResolved {
                let key: Option<String> = row.try_get("decision_key").map_err(other)?;
                edit_message_ids = sqlx::query_scalar("SELECT m.message_id FROM telegram_message m JOIN outbox o ON o.id = m.outbox_id WHERE o.resolved_at IS NOT NULL AND m.decision_key = $1 AND m.chat_id = $2 AND m.resolved_at IS NULL ORDER BY m.message_id")
                    .bind(key)
                    .bind(chat_id)
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(other)?;
                if edit_message_ids.is_empty() {
                    suppress(&mut tx, id, now).await?;
                    continue;
                }
            }
            sqlx::query("UPDATE outbox SET claimed_until = $2 WHERE id = $1")
                .bind(id)
                .bind(now + Duration::milliseconds(lease_ms))
                .execute(&mut *tx)
                .await
                .map_err(other)?;
            let node_key = approval_node(&mut tx, &notice).await?;
            claimed.push(Claimed {
                id: OutboxId(id),
                priority: row.try_get("priority").map_err(other)?,
                notice,
                locale: preferences.locale,
                chat_id,
                member_id: MemberId::from_uuid(member),
                edit_message_ids,
                node_key,
            });
        }
        tx.commit().await.map_err(other)?;
        Ok(claimed)
    }

    async fn report(&self, id: OutboxId, result: DeliveryResult) -> Result<(), OutboxError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let found = sqlx::query("SELECT kind, decision_key, attempts, state, resolved_at IS NOT NULL AS resolved FROM outbox WHERE id = $1 FOR UPDATE")
            .bind(id.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?
            .ok_or(OutboxError::NotFound)?;
        let kind: String = found.try_get("kind").map_err(other)?;
        let resolution = kind == NoticeKind::DecisionResolved.as_str();
        let resolved: bool = found.try_get("resolved").map_err(other)?;
        let row = Reported {
            id: id.0,
            decision_key: found.try_get("decision_key").map_err(other)?,
            attempts: found.try_get("attempts").map_err(other)?,
            pending: found.try_get::<String, _>("state").map_err(other)? == "pending",
            stale: resolved && !resolution,
        };
        match result {
            DeliveryResult::Delivered { sent } => {
                delivered(&mut tx, &row, resolution, &sent, now).await?;
            }
            DeliveryResult::Retry { retry_after_s } => {
                let seconds = retry_after_s.min(MAX_RETRY_AFTER_SECS);
                let delay = Duration::seconds(i64::try_from(seconds).map_err(other)?);
                postpone(&mut tx, &row, delay, None, now).await?;
            }
            DeliveryResult::Failed { error } => {
                let exponent = u32::try_from(row.attempts + 1).unwrap_or(0).min(10);
                let delay = Duration::seconds((5 * 2_i64.pow(exponent)).min(MAX_BACKOFF_SECS));
                let error: String = error.chars().take(200).collect();
                postpone(&mut tx, &row, delay, Some(&error), now).await?;
            }
            DeliveryResult::BlockedByUser => {
                sqlx::query("UPDATE outbox SET claimed_until = NULL WHERE id = $1")
                    .bind(id.0)
                    .execute(&mut *tx)
                    .await
                    .map_err(other)?;
                let change = ChannelChange {
                    state: ChannelHealth::Unavailable,
                    reason: Some(ChannelReason::BlockedByUser),
                    detail: None,
                };
                write_channel_state(&mut tx, &change, false, now).await?;
            }
        }
        tx.commit().await.map_err(other)
    }

    async fn set_channel_state(&self, change: ChannelChange) -> Result<bool, OutboxError> {
        self.change_channel(change).await
    }

    async fn owner_reachable(&self) -> Result<(), OutboxError> {
        self.clear_blocked().await
    }

    async fn seen_update(&self, update_id: i64) -> Result<bool, OutboxError> {
        self.update_known(update_id).await
    }

    async fn record_update(&self, update_id: i64) -> Result<(), OutboxError> {
        self.remember_update(update_id).await
    }
}
