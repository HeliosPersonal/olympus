//! The execution history and the audit events of a project as one timeline.

use chrono::{DateTime, Utc};
use olympus_app::reads::EventPage;
use olympus_domain::ids::ProjectId;
use serde_json::Value;
use sqlx::{PgPool, Row};

/// A payload is read only to find the task it names, which must belong to the project. The
/// time of the `limit`th event cuts the page, so events that share it stay together.
pub(super) async fn read(
    pool: &PgPool,
    project: ProjectId,
    before: Option<DateTime<Utc>>,
    limit: u32,
) -> Result<EventPage, sqlx::Error> {
    let rows = sqlx::query(
        "WITH e AS (\
         SELECT h.id,h.occurred_at,h.event_name,h.actor,r.task_id,s.node_key,\
         h.from_status,h.to_status,0 AS log,h.seq \
         FROM olympus.execution_history h \
         JOIN olympus.run r ON r.id=h.run_id AND r.project_id=h.project_id \
         LEFT JOIN olympus.step s ON s.id=h.step_id AND s.project_id=h.project_id \
         WHERE h.project_id=$1 AND ($2::timestamptz IS NULL OR h.occurred_at < $2) \
         UNION ALL \
         SELECT a.id,a.occurred_at,a.event_name,a.actor,COALESCE(t.id,r.task_id),NULL,\
         NULL,NULL,1 AS log,a.seq \
         FROM olympus.audit_event a \
         LEFT JOIN olympus.task t ON t.project_id=a.project_id AND t.id::text=a.payload->>'task_id' \
         LEFT JOIN olympus.run r ON r.project_id=a.project_id AND r.id::text=a.payload->>'run_id' \
         WHERE a.project_id=$1 AND ($2::timestamptz IS NULL OR a.occurred_at < $2)), \
         cut AS (SELECT occurred_at FROM e ORDER BY occurred_at DESC OFFSET $3 - 1 LIMIT 1) \
         SELECT json_build_object('id',e.id,'time',e.occurred_at,'label',e.event_name,\
         'actor',e.actor,'task_id',e.task_id,'node_key',e.node_key,'from',e.from_status,\
         'to',e.to_status) AS event, e.occurred_at, \
         EXISTS (SELECT 1 FROM e o WHERE o.occurred_at < (SELECT occurred_at FROM cut)) AS older \
         FROM e WHERE e.occurred_at >= COALESCE((SELECT occurred_at FROM cut), '-infinity') \
         ORDER BY e.occurred_at DESC, e.log, e.seq DESC",
    )
    .bind(project.as_uuid())
    .bind(before)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await?;
    let next_before = match rows.last() {
        Some(last) if last.try_get("older")? => Some(last.try_get("occurred_at")?),
        _ => None,
    };
    Ok(EventPage {
        events: rows
            .iter()
            .map(|row| row.try_get::<Value, _>("event"))
            .collect::<Result<_, _>>()?,
        next_before,
    })
}
