use crate::{
    clock::Clock,
    ids::{AttemptId, ProjectId, RunId, StepId, new_id},
};
use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Row};

pub use olympus_app::execution::{Claim, HeartbeatOutcome};
pub use olympus_domain::storage::claims::ClaimRef;
pub use olympus_domain::storage::claims::{ClaimConfig, ClaimConfigError};
#[derive(Debug, thiserror::Error)]
pub enum ClaimError {
    #[error("stale claim")]
    Stale { current_token: Option<i64> },
    #[error("lease expired")]
    LeaseExpired,
    #[error("claim timed out")]
    Timeout,
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
    #[error("database error: {0}")]
    Database(sqlx::Error),
}
impl From<ClaimConfigError> for ClaimError {
    fn from(error: ClaimConfigError) -> Self {
        match error {
            ClaimConfigError::InvalidConfiguration => {
                Self::InvalidConfig("invalid claim configuration".into())
            }
            ClaimConfigError::InvalidLookup(key) => Self::InvalidConfig(key.into()),
        }
    }
}
impl From<sqlx::Error> for ClaimError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::Database(ref d) = e
            && matches!(d.code().as_deref(), Some("55P03" | "57014"))
        {
            return Self::Timeout;
        }
        Self::Database(e)
    }
}

/// Node kinds that occupy an agent slot while claimed.
fn is_capped(kind: &str) -> bool {
    matches!(kind, "agent" | "llm" | "operation")
}

const ACTIVE_SLOTS_SQL: &str = "SELECT count(*) FROM olympus.step WHERE status = 'claimed' AND node_kind IN ('agent', 'llm', 'operation')";

pub async fn claim_next(
    pool: &PgPool,
    clock: &dyn Clock,
    worker_id: &str,
    cfg: &ClaimConfig,
) -> Result<Option<Claim>, ClaimError> {
    cfg.validate()?;
    let mut kinds: Vec<String> = cfg
        .kinds
        .iter()
        .map(|k| {
            serde_json::to_value(k)
                .expect("node kind serializes")
                .as_str()
                .expect("node kind is string")
                .to_owned()
        })
        .collect();
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '1s'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '2s'")
        .execute(&mut *tx)
        .await?;
    // An idle poll takes no lock: only kinds with a ready step go on.
    let ready_kinds: Vec<String> = sqlx::query_scalar("SELECT DISTINCT s.node_kind::text FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id AND r.project_id=s.project_id WHERE s.status='ready' AND s.available_at <= $1 AND s.node_kind::text = ANY($2) AND r.status='running' AND r.semantics_version = ANY($3)").bind(clock.now()).bind(&kinds).bind(&cfg.supported_semantics).fetch_all(&mut *tx).await?;
    kinds.retain(|kind| ready_kinds.contains(kind));
    if kinds.iter().any(|kind| is_capped(kind)) {
        // The capacity row lock serializes capped claims across processes until commit.
        // It is the only extra lock and is always taken first.
        let max_active: i32 = sqlx::query_scalar(
            "SELECT max_active FROM olympus.capacity WHERE scope = 'agent_jobs' FOR UPDATE",
        )
        .fetch_one(&mut *tx)
        .await?;
        let active: i64 = sqlx::query_scalar(ACTIVE_SLOTS_SQL)
            .fetch_one(&mut *tx)
            .await?;
        if active >= i64::from(max_active) {
            kinds.retain(|kind| !is_capped(kind));
        }
    }
    if kinds.is_empty() {
        tx.commit().await?;
        return Ok(None);
    }
    // Read the clock after the lock, so an attempt never starts before the end of the
    // attempt that freed its slot.
    let now = clock.now();
    let expires = now + Duration::milliseconds(cfg.lease_ms);
    // Select candidates without locks, then lock run before step. Inserting an
    // attempt takes a foreign-key lock on the run, so step-first locking can
    // deadlock against cancellation, which locks the run before its steps.
    let candidates: Vec<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as("SELECT s.id,s.run_id FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id AND r.project_id=s.project_id WHERE s.status='ready' AND s.available_at <= $1 AND s.node_kind::text = ANY($2) AND r.status='running' AND r.semantics_version = ANY($3) ORDER BY s.available_at,s.id LIMIT 100").bind(now).bind(&kinds).bind(&cfg.supported_semantics).fetch_all(&mut *tx).await?;
    let mut selected = None;
    for (candidate, run) in candidates {
        let locked: Option<uuid::Uuid> = sqlx::query_scalar(
            "SELECT id FROM olympus.run WHERE id=$1 AND status='running' FOR UPDATE SKIP LOCKED",
        )
        .bind(run)
        .fetch_optional(&mut *tx)
        .await?;
        if locked.is_none() {
            continue;
        }
        let row = sqlx::query("SELECT id,run_id,project_id,node_key,node_kind::text AS node_kind,iteration FROM olympus.step WHERE id=$1 AND status='ready' AND available_at <= $2 AND node_kind::text = ANY($3) FOR UPDATE SKIP LOCKED").bind(candidate).bind(now).bind(&kinds).fetch_optional(&mut *tx).await?;
        if row.is_some() {
            selected = row;
            break;
        }
    }
    let Some(row) = selected else {
        tx.commit().await?;
        return Ok(None);
    };
    let step_id = StepId(row.try_get("id")?);
    let run_id = RunId(row.try_get("run_id")?);
    let project_id = ProjectId(row.try_get("project_id")?);
    let node_key = row.try_get("node_key")?;
    let kind: String = row.try_get("node_kind")?;
    let node_kind = serde_json::from_value(serde_json::Value::String(kind))
        .map_err(|e| ClaimError::InvalidConfig(e.to_string()))?;
    let iteration = row.try_get("iteration")?;
    let updated = sqlx::query("UPDATE olympus.step SET status = 'claimed', fencing_token = fencing_token + 1, lease_owner = $2, lease_expires_at = $3, attempt_count = attempt_count + 1, updated_at = $4 WHERE id = $1 RETURNING fencing_token, attempt_count").bind(step_id.as_uuid()).bind(worker_id).bind(expires).bind(now).fetch_one(&mut *tx).await?;
    let fencing_token: i64 = updated.try_get("fencing_token")?;
    let attempt_no: i32 = updated.try_get("attempt_count")?;
    let attempt_id = AttemptId(new_id());
    sqlx::query("INSERT INTO olympus.attempt (id, project_id, run_id, step_id, attempt_no, iteration, fencing_token, worker_id, status, started_at, lease_expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9,$10)").bind(attempt_id.as_uuid()).bind(project_id.as_uuid()).bind(run_id.as_uuid()).bind(step_id.as_uuid()).bind(attempt_no).bind(iteration).bind(fencing_token).bind(worker_id).bind(now).bind(expires).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, attempt_id, event_name, schema_version, from_status, to_status, actor, payload, occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.claimed',1,'ready','claimed',$6,$7,$8)").bind(new_id()).bind(project_id.as_uuid()).bind(run_id.as_uuid()).bind(step_id.as_uuid()).bind(attempt_id.as_uuid()).bind(format!("orchestrator:{worker_id}")).bind(serde_json::json!({"schema_version":1,"fencing_token":fencing_token,"attempt_no":attempt_no,"lease_expires_at":expires})).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(Claim {
        step_id,
        run_id,
        project_id,
        node_key,
        node_kind,
        iteration,
        attempt_id,
        attempt_no,
        fencing_token,
        worker_id: worker_id.to_owned(),
        lease_expires_at: expires,
    }))
}

async fn stale(conn: &mut sqlx::PgConnection, claim: &ClaimRef) -> Result<ClaimError, ClaimError> {
    let token =
        sqlx::query_scalar::<_, i64>("SELECT fencing_token FROM olympus.step WHERE id = $1")
            .bind(claim.step_id.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(ClaimError::Stale {
        current_token: token,
    })
}

pub async fn heartbeat(
    pool: &PgPool,
    clock: &dyn Clock,
    claim: &ClaimRef,
    cfg: &ClaimConfig,
) -> Result<HeartbeatOutcome, ClaimError> {
    cfg.validate()?;
    let now = clock.now();
    let expires = now + Duration::milliseconds(cfg.lease_ms);
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '1s'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '2s'")
        .execute(&mut *tx)
        .await?;
    let row = sqlx::query("SELECT fencing_token, status::text AS status, lease_expires_at FROM olympus.step WHERE id = $1 FOR UPDATE")
        .bind(claim.step_id.as_uuid()).fetch_optional(&mut *tx).await?;
    let Some(row) = row else {
        return Err(ClaimError::Stale {
            current_token: None,
        });
    };
    let token: i64 = row.try_get("fencing_token")?;
    let status: String = row.try_get("status")?;
    if token != claim.fencing_token || status != "claimed" {
        return Err(ClaimError::Stale {
            current_token: Some(token),
        });
    }
    let old_expiry: DateTime<Utc> = row.try_get("lease_expires_at")?;
    if old_expiry <= now {
        return Err(ClaimError::LeaseExpired);
    }
    sqlx::query("UPDATE olympus.step SET lease_expires_at = $2, updated_at = $3 WHERE id = $1")
        .bind(claim.step_id.as_uuid())
        .bind(expires)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE olympus.attempt SET lease_expires_at = $3 WHERE step_id = $1 AND fencing_token = $2 AND status = 'started'")
        .bind(claim.step_id.as_uuid()).bind(claim.fencing_token).bind(expires).execute(&mut *tx).await?;
    let cancel_requested: bool = sqlx::query_scalar("SELECT r.status = 'cancelling' FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id WHERE s.id=$1").bind(claim.step_id.as_uuid()).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(HeartbeatOutcome {
        cancel_requested,
        lease_expires_at: expires,
    })
}

pub async fn require_current(
    conn: &mut sqlx::PgConnection,
    claim: &ClaimRef,
) -> Result<(), ClaimError> {
    let row = sqlx::query(
        "SELECT fencing_token, status::text AS status FROM olympus.step WHERE id = $1 FOR UPDATE",
    )
    .bind(claim.step_id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    match row {
        None => Err(ClaimError::Stale {
            current_token: None,
        }),
        Some(row) => {
            let token: i64 = row.try_get("fencing_token")?;
            let status: String = row.try_get("status")?;
            if token == claim.fencing_token && status == "claimed" {
                Ok(())
            } else {
                Err(ClaimError::Stale {
                    current_token: Some(token),
                })
            }
        }
    }
}

pub async fn finish_claim(
    conn: &mut sqlx::PgConnection,
    clock: &dyn Clock,
    claim: &ClaimRef,
    step_to: crate::domain::status::StepStatus,
    attempt_to: crate::domain::status::AttemptStatus,
) -> Result<(), ClaimError> {
    let now = clock.now();
    let step_status = serde_json::to_value(step_to)
        .expect("step status serializes")
        .as_str()
        .expect("status is string")
        .to_owned();
    let attempt_status = serde_json::to_value(attempt_to)
        .expect("attempt status serializes")
        .as_str()
        .expect("status is string")
        .to_owned();
    use sqlx::Connection;
    let mut tx = conn.begin().await?;
    let updated = sqlx::query("UPDATE olympus.step SET status = $3::olympus.step_status, finished_at = $4, updated_at = $4, lease_owner = NULL, lease_expires_at = NULL WHERE id = $1 AND fencing_token = $2 AND status = 'claimed'")
        .bind(claim.step_id.as_uuid()).bind(claim.fencing_token).bind(step_status).bind(now).execute(&mut *tx).await?;
    if updated.rows_affected() == 0 {
        return Err(stale(&mut tx, claim).await?);
    }
    sqlx::query("UPDATE olympus.attempt SET status = $3::olympus.attempt_status, finished_at = $4 WHERE step_id = $1 AND fencing_token = $2 AND status = 'started'")
        .bind(claim.step_id.as_uuid()).bind(claim.fencing_token).bind(attempt_status).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn reclaim_expired(
    pool: &PgPool,
    clock: &dyn Clock,
    worker_id: &str,
    cfg: &ClaimConfig,
) -> Result<Vec<StepId>, ClaimError> {
    cfg.validate()?;
    let now = clock.now();
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '1s'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '2s'")
        .execute(&mut *tx)
        .await?;
    // Claims of running runs fill the batch first: their work is waiting. Claims of other runs
    // are reclaimed as well, so that they keep no agent slot.
    let candidates: Vec<(uuid::Uuid, uuid::Uuid)> = sqlx::query_as("SELECT s.id,s.run_id FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id WHERE s.status='claimed' AND s.lease_expires_at <= $1 ORDER BY (r.status<>'running'),s.lease_expires_at,s.id LIMIT $2").bind(now).bind(cfg.reclaim_batch).fetch_all(&mut *tx).await?;
    let mut reclaimed = Vec::new();
    for (id, run) in candidates {
        let run_status: Option<String> = sqlx::query_scalar(
            "SELECT status::text FROM olympus.run WHERE id=$1 FOR UPDATE SKIP LOCKED",
        )
        .bind(run)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(run_status) = run_status else {
            continue;
        };
        // A cancelling or finished run never gets its step back.
        let resumable = matches!(run_status.as_str(), "running" | "blocked");
        let row = sqlx::query("SELECT id,project_id,run_id,fencing_token,attempt_count,max_attempts FROM olympus.step WHERE id=$1 AND status='claimed' AND lease_expires_at <= $2 FOR UPDATE SKIP LOCKED").bind(id).bind(now).fetch_optional(&mut *tx).await?;
        let Some(row) = row else { continue };
        let step_id = StepId(row.try_get("id")?);
        let project_id = ProjectId(row.try_get("project_id")?);
        let run_id = RunId(row.try_get("run_id")?);
        let token: i64 = row.try_get("fencing_token")?;
        let ceiling = resumable
            && row.try_get::<i32, _>("attempt_count")? >= row.try_get::<i32, _>("max_attempts")?;
        let attempt_id: Option<uuid::Uuid> = sqlx::query_scalar("UPDATE olympus.attempt SET status='abandoned',finished_at=$3 WHERE step_id=$1 AND fencing_token=$2 AND status='started' RETURNING id").bind(step_id.as_uuid()).bind(token).bind(now).fetch_optional(&mut *tx).await?;
        let status = match (resumable, ceiling) {
            (false, _) => "cancelled",
            (true, true) => "failed",
            (true, false) => "ready",
        };
        sqlx::query("UPDATE olympus.step SET status=$3::olympus.step_status,available_at=$2,lease_owner=NULL,lease_expires_at=NULL,updated_at=$2,finished_at=CASE WHEN $3='ready' THEN NULL ELSE $2 END WHERE id=$1").bind(step_id.as_uuid()).bind(now).bind(status).execute(&mut *tx).await?;
        if ceiling {
            sqlx::query("UPDATE olympus.run SET status='failed',status_reason='attempt_ceiling',updated_at=$2,finished_at=$2 WHERE id=$1").bind(run_id.as_uuid()).bind(now).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,'attempt_ceiling','blocking','attempt_ceiling',$6)").bind(new_id()).bind(project_id.as_uuid()).bind(run_id.as_uuid()).bind(step_id.as_uuid()).bind(attempt_id).bind(now).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,cause,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.lease_expired',1,'claimed',$6,'lease_expired',$7,$8,$9)").bind(new_id()).bind(project_id.as_uuid()).bind(run_id.as_uuid()).bind(step_id.as_uuid()).bind(attempt_id).bind(status).bind(format!("orchestrator:{worker_id}")).bind(serde_json::json!({"schema_version":1,"fencing_token":token})).bind(now).execute(&mut *tx).await?;
        reclaimed.push(step_id);
    }
    tx.commit().await?;
    Ok(reclaimed)
}

pub async fn active_agent_slots(pool: &PgPool) -> Result<i64, ClaimError> {
    Ok(sqlx::query_scalar(ACTIVE_SLOTS_SQL).fetch_one(pool).await?)
}
