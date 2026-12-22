use super::StorageError;
use crate::{
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId, new_id},
};
use chrono::{DateTime, Utc};
use sqlx::{PgConnection, Row};

pub struct NewHistory {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub step_id: Option<StepId>,
    pub attempt_id: Option<AttemptId>,
    pub event_name: &'static str,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub cause: Option<String>,
    pub actor: Actor,
    pub payload: serde_json::Value,
    pub occurred_at: DateTime<Utc>,
}
pub async fn append(conn: &mut PgConnection, ev: &NewHistory) -> Result<i64, StorageError> {
    let row = sqlx::query("INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, attempt_id, event_name, schema_version, from_status, to_status, cause, actor, payload, occurred_at) VALUES ($1,$2,$3,$4,$5,$6,1,$7,$8,$9,$10,$11,$12) RETURNING seq")
        .bind(new_id()).bind(ev.project_id.as_uuid()).bind(ev.run_id.as_uuid()).bind(ev.step_id.map(|id| id.as_uuid())).bind(ev.attempt_id.map(|id| id.as_uuid())).bind(ev.event_name)
        .bind(&ev.from_status).bind(&ev.to_status).bind(&ev.cause).bind(ev.actor.as_history_string()).bind(&ev.payload).bind(ev.occurred_at).fetch_one(conn).await?;
    Ok(row.try_get("seq")?)
}
