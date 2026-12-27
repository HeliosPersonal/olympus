//! PostgreSQL adapter of [`CiLedger`].

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::delivery::ports::{CallStatus, CiLedger, DeliveryLedgerError};
use olympus_domain::{
    ids::{RunId, StepId},
    tools::OperationKind,
};
use uuid::Uuid;

use super::ledger::{PgDeliveryLedger, adapter};

fn status((state, finished_at): (String, Option<DateTime<Utc>>)) -> CallStatus {
    CallStatus { state, finished_at }
}

#[async_trait]
impl CiLedger for PgDeliveryLedger {
    async fn call(&self, id: Uuid) -> Result<CallStatus, DeliveryLedgerError> {
        sqlx::query_as("SELECT state,finished_at FROM olympus.tool_call WHERE id=$1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .map(status)
            .map_err(adapter)
    }

    async fn succeeded_call(
        &self,
        run: RunId,
        step: Option<StepId>,
        operation: OperationKind,
        repository: &str,
        head_sha: &str,
    ) -> Result<Option<CallStatus>, DeliveryLedgerError> {
        let row = sqlx::query_as(
            "SELECT state,finished_at FROM olympus.tool_call \
             WHERE run_id=$1 AND ($2::uuid IS NULL OR step_id=$2) AND role='integration' \
             AND operation=$3 AND state='succeeded' AND request->'operation'->>'head_sha'=$4 \
             AND repository=$5 \
             ORDER BY finished_at DESC LIMIT 1",
        )
        .bind(run.as_uuid())
        .bind(step.map(|step| step.as_uuid()))
        .bind(operation.as_str())
        .bind(head_sha)
        .bind(repository)
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?;
        Ok(row.map(status))
    }

    async fn has_pull_request(&self, run: RunId) -> Result<bool, DeliveryLedgerError> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.pull_request \
             WHERE run_id=$1 AND role='integration')",
        )
        .bind(run.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)
    }
}
