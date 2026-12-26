//! PostgreSQL side of [`Maintenance`]; it reads, and writes only the audit checkpoint.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use olympus_app::maintenance::{Maintenance, MaintenanceError};
use olympus_domain::{
    artifacts::key::StorageKey,
    maintenance::{OpsSnapshot, TEMPORARY_TTL_DAYS, TRANSCRIPT_TTL_DAYS},
};
use sqlx::{PgPool, Row, postgres::PgRow};

use crate::{clock::SharedClock, storage::audit};

const TRANSCRIPT_MEDIA_TYPE: &str = "application/x-olympus-transcript";
const BUNDLE_MEDIA_TYPE: &str = "application/x-git-bundle";

const SNAPSHOT: &str = "SELECT \
 (SELECT min(s.available_at) FROM olympus.step s JOIN olympus.run r ON r.id = s.run_id \
   WHERE s.status = 'ready' AND r.status = 'running' AND s.available_at <= $1 \
   AND EXISTS (SELECT 1 FROM olympus.capacity WHERE scope = 'agent_jobs' AND max_active > 0)) AS ready_since, \
 (SELECT count(*) FROM olympus.execution_history WHERE event_name = 'workflow.step.lease_expired') AS lease_expirations, \
 (SELECT min(due_at) FROM olympus.outbox WHERE state = 'pending' AND due_at <= $1) AS outbox_due_since, \
 (SELECT count(*) FROM olympus.step WHERE status = 'blocked' AND status_reason = 'quota_exhausted') AS quota_parked, \
 (SELECT count(*) FROM pg_stat_activity WHERE usename = current_user) AS connections_used, \
 (SELECT rolconnlimit::bigint FROM pg_roles WHERE rolname = current_user) AS connections_limit, \
 (SELECT last_seen_at FROM olympus.orchestrator_instance WHERE worker_id = $2) AS last_seen_at";

const JOB_OUTCOMES: &str = "SELECT outcome::text AS outcome, count(*) AS jobs FROM olympus.agent_job \
 WHERE state = 'finished' AND outcome IS NOT NULL GROUP BY 1";

const EXPIRED: &str = "SELECT a.storage_key FROM olympus.artifact a \
 LEFT JOIN olympus.run r ON r.id = a.run_id \
 WHERE (a.media_type = $1 AND a.created_at < $2) \
    OR (a.media_type = $3 AND a.created_at < $4 AND r.status = 'succeeded')";

pub struct PgMaintenance {
    pool: PgPool,
    clock: SharedClock,
}

impl PgMaintenance {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn storage(error: impl std::fmt::Display) -> MaintenanceError {
    MaintenanceError::Storage(error.to_string())
}

/// Negative values (a future instant, an unlimited role) clamp to zero.
fn unsigned(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn count(row: &PgRow, column: &str) -> Result<u64, MaintenanceError> {
    row.try_get::<i64, _>(column).map(unsigned).map_err(storage)
}

fn age(row: &PgRow, column: &str, now: DateTime<Utc>) -> Result<Option<u64>, MaintenanceError> {
    let since: Option<DateTime<Utc>> = row.try_get(column).map_err(storage)?;
    Ok(since.map(|since| unsigned((now - since).num_seconds())))
}

#[async_trait]
impl Maintenance for PgMaintenance {
    async fn snapshot(&self, worker_id: &str) -> Result<OpsSnapshot, MaintenanceError> {
        let now = self.clock.now();
        let row = sqlx::query(SNAPSHOT)
            .bind(now)
            .bind(worker_id)
            .fetch_one(&self.pool)
            .await
            .map_err(storage)?;
        let job_outcomes = sqlx::query(JOB_OUTCOMES)
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?
            .iter()
            .map(|row| {
                Ok((
                    row.try_get("outcome").map_err(storage)?,
                    count(row, "jobs")?,
                ))
            })
            .collect::<Result<_, MaintenanceError>>()?;
        Ok(OpsSnapshot {
            ready_step_age_seconds: age(&row, "ready_since", now)?.unwrap_or(0),
            lease_expirations: count(&row, "lease_expirations")?,
            outbox_pending_age_seconds: age(&row, "outbox_due_since", now)?.unwrap_or(0),
            job_outcomes,
            quota_parked_steps: count(&row, "quota_parked")?,
            db_connections_used: count(&row, "connections_used")?,
            db_connections_limit: count(&row, "connections_limit")?,
            tick_age_seconds: age(&row, "last_seen_at", now)?,
            ..OpsSnapshot::default()
        })
    }

    async fn expired_objects(&self) -> Result<Vec<StorageKey>, MaintenanceError> {
        let now = self.clock.now();
        let keys: Vec<String> = sqlx::query_scalar(EXPIRED)
            .bind(TRANSCRIPT_MEDIA_TYPE)
            .bind(now - Duration::days(TRANSCRIPT_TTL_DAYS))
            .bind(BUNDLE_MEDIA_TYPE)
            .bind(now - Duration::days(TEMPORARY_TTL_DAYS))
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        keys.iter()
            .map(|key| StorageKey::parse(key).map_err(storage))
            .collect()
    }

    async fn write_audit_checkpoint(&self) -> Result<(), MaintenanceError> {
        audit::write_checkpoint(&self.pool, self.clock.as_ref())
            .await
            .map(|_| ())
            .map_err(storage)
    }
}
