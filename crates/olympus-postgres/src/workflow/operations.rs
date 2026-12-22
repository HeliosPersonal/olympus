use crate::{clock::Clock, ids::new_id};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use super::transitions::StepRow;

pub use olympus_domain::workflow::operations::OperationState;

#[derive(sqlx::Type)]
#[sqlx(type_name = "operation_state", rename_all = "snake_case")]
enum DbOperationState {
    Reserved,
    Dispatched,
    Confirmed,
    Uncertain,
    Failed,
}
impl From<DbOperationState> for OperationState {
    fn from(value: DbOperationState) -> Self {
        match value {
            DbOperationState::Reserved => Self::Reserved,
            DbOperationState::Dispatched => Self::Dispatched,
            DbOperationState::Confirmed => Self::Confirmed,
            DbOperationState::Uncertain => Self::Uncertain,
            DbOperationState::Failed => Self::Failed,
        }
    }
}
#[derive(Debug, Clone)]
pub struct OperationRow {
    pub id: Uuid,
    pub operation_key: String,
    pub kind: String,
    pub state: OperationState,
    pub request: serde_json::Value,
    pub result: Option<serde_json::Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum OperationError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

pub async fn reserve(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    step: &StepRow,
    kind: &str,
    request: serde_json::Value,
) -> Result<OperationRow, OperationError> {
    let key = format!("{}:{}:{}", step.run_id, step.node_key, step.iteration);
    sqlx::query("INSERT INTO olympus.operation (id, project_id, run_id, step_id, operation_key, kind, request, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$8) ON CONFLICT (project_id, operation_key) DO NOTHING")
        .bind(new_id()).bind(step.project_id.as_uuid()).bind(step.run_id.as_uuid()).bind(step.id.as_uuid())
        .bind(&key).bind(kind).bind(request).bind(clock.now())
        .execute(&mut *conn).await?;
    let row = sqlx::query("SELECT id, operation_key, kind, state, request, result FROM olympus.operation WHERE project_id = $1 AND operation_key = $2")
        .bind(step.project_id.as_uuid()).bind(&key).fetch_one(&mut *conn).await?;
    Ok(OperationRow {
        id: row.try_get("id")?,
        operation_key: row.try_get("operation_key")?,
        kind: row.try_get("kind")?,
        state: row.try_get::<DbOperationState, _>("state")?.into(),
        request: row.try_get("request")?,
        result: row.try_get("result")?,
    })
}
