//! Reminders of decisions that still wait: after one hour, four hours and then daily.

use chrono::{DateTime, Utc};
use olympus_app::owner_channel::OutboxError;
use olympus_domain::owner_channel::{NoticeKind, latest_reminder};
use sqlx::{PgConnection, Row};

use super::{NewOutbox, PgOutbox, enqueue, other, project::WANTED, project::task_notice};

/// Adds the newest due reminder of every item that asks the owner for something.
pub(super) async fn remind(
    conn: &mut PgConnection,
    outbox: &PgOutbox,
    now: DateTime<Utc>,
) -> Result<usize, OutboxError> {
    let rows = sqlx::query(&format!(
        "{WANTED} SELECT w.item_id, w.kind, w.project_id, w.run_id, w.task_key, w.task_title, w.since FROM wanted w WHERE w.kind IN ('human_decision','production_approval','rollback_approval','blocked_run')"
    ))
    .fetch_all(&mut *conn)
    .await
    .map_err(other)?;
    let mut added = 0;
    for row in rows {
        let since: DateTime<Utc> = row.try_get("since").map_err(other)?;
        let Some(n) = latest_reminder(since, now) else {
            continue;
        };
        let item: String = row.try_get("item_id").map_err(other)?;
        let kind: String = row.try_get("kind").map_err(other)?;
        let mut notice = task_notice(&row, NoticeKind::Reminder).map_err(other)?;
        notice.item_id = Some(item.clone());
        notice.inbox_kind = Some(kind.parse().map_err(other)?);
        notice.at = Some(since);
        let new = NewOutbox {
            notice,
            priority: "high",
            // `since` separates the waiting episodes of one item.
            dedupe_key: format!("reminder:{item}:{}:{n}", since.timestamp_micros()),
            decision_key: Some(item),
        };
        added += usize::from(enqueue(conn, outbox.clock.as_ref(), &new).await?);
    }
    Ok(added)
}
