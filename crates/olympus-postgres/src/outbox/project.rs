//! Projects execution state into the outbox. It keeps no history cursor.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::owner_channel::{OutboxError, OutboxProjector};
use olympus_domain::{
    ids::{ProjectId, RunId},
    owner_channel::{Notice, NoticeKind},
};
use sqlx::{PgConnection, Row, postgres::PgRow};
use std::collections::HashSet;
use uuid::Uuid;

use super::{NewOutbox, PgOutbox, digest::digest, enqueue, other, reminders::remind};
use crate::owner_channel::preferences;
use olympus_domain::ids::MemberId;

/// A stored text is far longer than the rendered one and fits the payload limit.
const STORED_CHARS: usize = 300;

/// The open decisions of the inbox as notice kinds.
pub(super) const WANTED: &str = "WITH wanted AS (SELECT i.*, CASE i.kind WHEN 'human_decision' THEN 'decision_needed' WHEN 'production_approval' THEN 'production_decision' WHEN 'rollback_approval' THEN 'rollback_decision' WHEN 'blocked_run' THEN 'run_blocked' ELSE i.kind END AS notice_kind FROM decision_inbox_item i WHERE NOT (i.kind = 'blocked_run' AND i.reason = 'paused_by_owner'))";

/// What happened since the binding was confirmed.
const EVENTS: &str = "WITH event AS (
    SELECT CASE r.status WHEN 'failed' THEN 'run_failed' ELSE 'task_finished' END AS kind,
           r.id AS source, r.id AS run_id, NULL::int AS pr_number
    FROM run r
    WHERE r.status IN ('failed','succeeded') AND coalesce(r.finished_at, r.updated_at) >= $1
    UNION ALL
    SELECT 'ci_failed', sr.step_id, sr.run_id, NULL
    FROM step_receipt sr
    WHERE sr.detail->>'ci_conclusion' = 'failure' AND sr.recorded_at >= $1
    UNION ALL
    SELECT 'pull_request_opened', p.id, p.run_id, p.number
    FROM pull_request p
    WHERE p.created_at >= $1
)
SELECT e.kind, e.source, e.run_id, e.pr_number, r.project_id, t.task_key, t.title AS task_title
FROM event e
JOIN run r ON r.id = e.run_id
JOIN task t ON t.id = r.task_id AND t.project_id = r.project_id
WHERE NOT EXISTS (SELECT 1 FROM outbox o WHERE o.dedupe_key = e.kind || ':' || e.source::text)";

fn kind(name: &str) -> Result<NoticeKind, OutboxError> {
    serde_json::from_value(name.into()).map_err(other)
}

fn stored(text: String) -> String {
    text.chars().take(STORED_CHARS).collect()
}

pub(super) fn task_notice(row: &PgRow, kind: NoticeKind) -> Result<Notice, sqlx::Error> {
    let mut notice = Notice::new(kind);
    notice.project_id = Some(ProjectId::from_uuid(row.try_get("project_id")?));
    notice.run_id = Some(RunId::from_uuid(row.try_get("run_id")?));
    notice.task_key = Some(stored(row.try_get("task_key")?));
    notice.task_title = Some(stored(row.try_get("task_title")?));
    Ok(notice)
}

/// Closes the rows whose decision left the inbox and returns the number of resolutions added.
async fn resolve(
    conn: &mut PgConnection,
    outbox: &PgOutbox,
    now: DateTime<Utc>,
) -> Result<usize, OutboxError> {
    let gone = "o.resolved_at IS NULL AND o.decision_key IS NOT NULL AND o.kind <> 'decision_resolved' AND NOT EXISTS (SELECT 1 FROM wanted w WHERE w.item_id = o.decision_key AND (w.notice_kind = o.kind OR (o.kind = 'reminder' AND w.kind <> 'quota_parked')))";
    let unsent = "o.state = 'pending' AND o.claimed_until IS NULL";
    let rows = sqlx::query(&format!(
        "{WANTED} UPDATE outbox o SET resolved_at = $1, state = CASE WHEN {unsent} THEN 'suppressed' ELSE o.state END, delivered_at = CASE WHEN {unsent} THEN $1 ELSE o.delivered_at END WHERE {gone} RETURNING o.id, o.kind, o.state, o.decision_key, o.payload"
    ))
    .bind(now)
    .fetch_all(&mut *conn)
    .await
    .map_err(other)?;
    let mut sent = Vec::new();
    for row in rows {
        if row.try_get::<String, _>("state").map_err(other)? != "suppressed" {
            let reminder = row.try_get::<String, _>("kind").map_err(other)? == "reminder";
            sent.push((reminder, row));
        }
    }
    // One resolution edits every message of a decision, so its own notice describes it best.
    sent.sort_by_key(|(reminder, _)| *reminder);
    let mut resolved = HashSet::new();
    let mut added = 0;
    for (_, row) in sent {
        let id: Uuid = row.try_get("id").map_err(other)?;
        let key: String = row.try_get("decision_key").map_err(other)?;
        if !resolved.insert(key.clone()) {
            continue;
        }
        let mut notice: Notice =
            serde_json::from_value(row.try_get("payload").map_err(other)?).map_err(other)?;
        notice.kind = NoticeKind::DecisionResolved;
        describe_resolution(conn, &key, &mut notice, now).await?;
        let new = NewOutbox {
            notice,
            priority: "high",
            dedupe_key: format!("resolved:{id}"),
            decision_key: Some(key),
        };
        added += usize::from(enqueue(conn, outbox.clock.as_ref(), &new).await?);
    }
    Ok(added)
}

/// Sets the outcome and who reached it, from the step or the run of the decision key.
async fn describe_resolution(
    conn: &mut PgConnection,
    key: &str,
    notice: &mut Notice,
    now: DateTime<Utc>,
) -> Result<(), OutboxError> {
    let (source, id) = key
        .split_once(':')
        .ok_or(OutboxError::InvalidArgument("decision key"))?;
    let id: Uuid = id.parse().map_err(other)?;
    let (status_sql, history_column) = if source == "step" {
        ("SELECT status::text FROM step WHERE id = $1", "step_id")
    } else {
        ("SELECT status::text FROM run WHERE id = $1", "run_id")
    };
    let status: Option<String> = sqlx::query_scalar(status_sql)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(other)?;
    let status = status.unwrap_or_default();
    notice.outcome = Some(match (source, status.as_str()) {
        ("step", "succeeded") => "approved".to_owned(),
        ("run", "running" | "succeeded") => "resumed".to_owned(),
        _ => status,
    });
    let last = sqlx::query(&format!(
        "SELECT actor, payload->>'channel' AS channel, occurred_at FROM execution_history WHERE {history_column} = $1 ORDER BY seq DESC LIMIT 1"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(other)?;
    let (mut actor, mut channel, mut at) = ("system", None, now);
    if let Some(row) = &last {
        let name: String = row.try_get("actor").map_err(other)?;
        if name.starts_with("owner:") {
            actor = "owner";
        }
        channel = row.try_get("channel").map_err(other)?;
        at = row.try_get("occurred_at").map_err(other)?;
    }
    notice.actor = Some(actor.to_owned());
    notice.channel = Some(channel.map_or_else(|| "portal".to_owned(), stored));
    notice.at = Some(at);
    Ok(())
}

/// Closes the rows that only an earlier binding saw, so that a decision which still waits is
/// enqueued again.
async fn reopen(
    conn: &mut PgConnection,
    confirmed: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), OutboxError> {
    sqlx::query("UPDATE outbox SET resolved_at = $2 WHERE resolved_at IS NULL AND decision_key IS NOT NULL AND kind NOT IN ('decision_resolved','reminder') AND state IN ('delivered','failed') AND created_at < $1")
        .bind(confirmed)
        .bind(now)
        .execute(conn)
        .await
        .map_err(other)?;
    Ok(())
}

async fn open_decisions(conn: &mut PgConnection, outbox: &PgOutbox) -> Result<usize, OutboxError> {
    let rows = sqlx::query(&format!(
        "{WANTED} SELECT w.item_id, w.notice_kind, w.project_id, w.run_id, w.task_key, w.task_title, w.reason, w.deadline FROM wanted w WHERE NOT EXISTS (SELECT 1 FROM outbox o WHERE o.decision_key = w.item_id AND o.resolved_at IS NULL AND o.kind NOT IN ('decision_resolved','reminder'))"
    ))
    .fetch_all(&mut *conn)
    .await
    .map_err(other)?;
    let mut added = 0;
    for row in rows {
        let name: String = row.try_get("notice_kind").map_err(other)?;
        let item: String = row.try_get("item_id").map_err(other)?;
        let mut notice = task_notice(&row, kind(&name)?).map_err(other)?;
        notice.item_id = Some(item.clone());
        let reason: Option<String> = row.try_get("reason").map_err(other)?;
        notice.reason = reason.map(stored);
        let parked = notice.kind == NoticeKind::QuotaParked;
        if parked {
            notice.resume_at = row.try_get("deadline").map_err(other)?;
        }
        let new = NewOutbox {
            notice,
            priority: if parked { "low" } else { "high" },
            dedupe_key: format!("{name}:{item}:{}", crate::ids::new_id()),
            decision_key: Some(item),
        };
        added += usize::from(enqueue(conn, outbox.clock.as_ref(), &new).await?);
    }
    Ok(added)
}

async fn events(
    conn: &mut PgConnection,
    outbox: &PgOutbox,
    since: DateTime<Utc>,
) -> Result<usize, OutboxError> {
    let rows = sqlx::query(EVENTS)
        .bind(since)
        .fetch_all(&mut *conn)
        .await
        .map_err(other)?;
    let mut added = 0;
    for row in rows {
        let name: String = row.try_get("kind").map_err(other)?;
        let source: Uuid = row.try_get("source").map_err(other)?;
        let mut notice = task_notice(&row, kind(&name)?).map_err(other)?;
        notice.pr_number = row.try_get("pr_number").map_err(other)?;
        let new = NewOutbox {
            priority: if notice.kind == NoticeKind::RunFailed {
                "high"
            } else {
                "low"
            },
            notice,
            dedupe_key: format!("{name}:{source}"),
            decision_key: None,
        };
        added += usize::from(enqueue(conn, outbox.clock.as_ref(), &new).await?);
    }
    Ok(added)
}

#[async_trait]
impl OutboxProjector for PgOutbox {
    async fn project(&self) -> Result<usize, OutboxError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let bound: Option<(DateTime<Utc>, Uuid)> = sqlx::query_as(
            "SELECT confirmed_at, member_id FROM telegram_binding WHERE state = 'active'",
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(other)?;
        let Some((confirmed, member)) = bound else {
            return Ok(0);
        };
        let mut added = resolve(&mut tx, self, now).await?;
        reopen(&mut tx, confirmed, now).await?;
        added += open_decisions(&mut tx, self).await?;
        added += events(&mut tx, self, confirmed).await?;
        added += remind(&mut tx, self, now).await?;
        let preferences = preferences::load(&mut tx, MemberId::from_uuid(member))
            .await
            .map_err(other)?;
        added += digest(&mut tx, self, &preferences, now).await?;
        tx.commit().await.map_err(other)?;
        Ok(added)
    }
}
