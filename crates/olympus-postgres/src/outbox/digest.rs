//! The daily digest, enqueued as pages: the bot actions since the previous digest and the figures
//! of the last 24 hours.

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use olympus_app::owner_channel::OutboxError;
use olympus_domain::{
    ids::{ProjectId, RunId},
    owner_channel::{DigestPage, Notice, NoticeKind, Preferences},
};
use sqlx::{PgConnection, Row};

use super::{NewOutbox, PgOutbox, enqueue, other};

const LINES_PER_PAGE: usize = 20;

/// One line per bot action of the window, in order.
const ACTIONS: &str = "SELECT to_char(occurred_at AT TIME ZONE $3, 'HH24:MI') || ' ' || coalesce(payload->>'command', payload->>'action') || ' ' || coalesce(payload->>'target', left(payload->>'run_id', 8), '-') || ' ' || (payload->>'outcome') FROM olympus.audit_event WHERE event_name IN ('telegram.command.executed','telegram.action.applied') AND occurred_at >= $1 AND occurred_at < $2 ORDER BY seq";

const COUNTS: &str = "SELECT (SELECT count(*) FROM olympus.execution_history WHERE event_name = 'workflow.run.succeeded' AND occurred_at >= $1 AND occurred_at < $2) AS finished, count(*) FILTER (WHERE kind = 'quota_parked') AS parked, count(*) FILTER (WHERE kind = 'blocked_run') AS blocked, count(*) FILTER (WHERE kind IN ('human_decision','production_approval','rollback_approval')) AS pending FROM olympus.decision_inbox_item";

fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The sum over the runs of the window; `None` when no run has a recorded cost.
async fn usage(
    conn: &mut PgConnection,
    outbox: &PgOutbox,
    from: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Result<Option<u64>, OutboxError> {
    let runs: Vec<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as(
        "SELECT project_id, id FROM olympus.run WHERE created_at >= $1 AND created_at < $2",
    )
    .bind(from)
    .bind(until)
    .fetch_all(conn)
    .await
    .map_err(other)?;
    let mut sum = None;
    for (project, run) in runs {
        let cost = outbox
            .usage
            .run_usd_micros(ProjectId::from_uuid(project), RunId::from_uuid(run))
            .await;
        if let Some(cost) = cost {
            sum = Some(cost.saturating_add(sum.unwrap_or(0)));
        }
    }
    Ok(sum)
}

async fn snapshot(
    conn: &mut PgConnection,
    outbox: &PgOutbox,
    date: NaiveDate,
    zone: &str,
    now: DateTime<Utc>,
) -> Result<Vec<DigestPage>, OutboxError> {
    let from = now - Duration::hours(24);
    // The actions reach back to the previous digest, so that a missed day loses none.
    let previous: Option<DateTime<Utc>> =
        sqlx::query_scalar("SELECT max(created_at) FROM outbox WHERE kind = 'digest'")
            .fetch_one(&mut *conn)
            .await
            .map_err(other)?;
    let lines: Vec<String> = sqlx::query_scalar(ACTIONS)
        .bind(previous.unwrap_or(from))
        .bind(now)
        .bind(zone)
        .fetch_all(&mut *conn)
        .await
        .map_err(other)?;
    let row = sqlx::query(COUNTS)
        .bind(from)
        .bind(now)
        .fetch_one(&mut *conn)
        .await
        .map_err(other)?;
    let column = |name: &str| row.try_get::<i64, _>(name).map(count).map_err(other);
    let mut first = DigestPage {
        date,
        page: 1,
        pages: count(i64::try_from(lines.len().div_ceil(LINES_PER_PAGE).max(1)).map_err(other)?),
        bot_actions: count(i64::try_from(lines.len()).map_err(other)?),
        usage_usd_micros: None,
        finished: column("finished")?,
        parked: column("parked")?,
        blocked: column("blocked")?,
        pending: column("pending")?,
        lines: Vec::new(),
    };
    first.usage_usd_micros = usage(conn, outbox, from, now).await?;
    Ok((1..=first.pages)
        .zip(
            lines
                .chunks(LINES_PER_PAGE)
                .map(<[String]>::to_vec)
                .chain(std::iter::repeat(Vec::new())),
        )
        .map(|(page, lines)| DigestPage {
            page,
            lines,
            ..first.clone()
        })
        .collect())
}

/// Enqueues the digest of the owner's local date once the digest time is reached.
pub(super) async fn digest(
    conn: &mut PgConnection,
    outbox: &PgOutbox,
    preferences: &Preferences,
    now: DateTime<Utc>,
) -> Result<usize, OutboxError> {
    let (date, time): (NaiveDate, NaiveTime) = sqlx::query_as(
        "SELECT ($1::timestamptz AT TIME ZONE $2)::date, ($1::timestamptz AT TIME ZONE $2)::time",
    )
    .bind(now)
    .bind(&preferences.timezone)
    .fetch_one(&mut *conn)
    .await
    .map_err(other)?;
    if time < preferences.digest_time {
        return Ok(0);
    }
    let sent: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE starts_with(dedupe_key, $1))",
    )
    .bind(format!("digest:{date}:"))
    .fetch_one(&mut *conn)
    .await
    .map_err(other)?;
    if sent {
        return Ok(0);
    }
    let mut added = 0;
    for page in snapshot(conn, outbox, date, &preferences.timezone, now).await? {
        let key = format!("digest:{date}:{}", page.page);
        let mut notice = Notice::new(NoticeKind::Digest);
        notice.digest = Some(page);
        let new = NewOutbox {
            notice,
            priority: "low",
            dedupe_key: key,
            decision_key: None,
        };
        added += usize::from(enqueue(conn, outbox.clock.as_ref(), &new).await?);
    }
    Ok(added)
}
