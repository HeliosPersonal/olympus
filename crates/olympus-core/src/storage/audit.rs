use super::{AuditCheckpoint, StorageError};
use crate::{
    clock::Clock,
    domain::actor::Actor,
    ids::{ProjectId, new_id},
};
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

pub type AuditId = Uuid;
pub struct NewAudit {
    pub project_id: Option<ProjectId>,
    pub actor: Actor,
    pub event_name: &'static str,
    pub payload: serde_json::Value,
    pub occurred_at: DateTime<Utc>,
}
pub async fn append(conn: &mut PgConnection, ev: &NewAudit) -> Result<AuditId, StorageError> {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.audit_event (id, project_id, actor, event_name, schema_version, payload, occurred_at) VALUES ($1,$2,$3,$4,1,$5,$6)")
        .bind(id).bind(ev.project_id.map(|id| id.as_uuid())).bind(ev.actor.as_history_string()).bind(ev.event_name).bind(&ev.payload).bind(ev.occurred_at).execute(conn).await?;
    Ok(id)
}
pub async fn write_checkpoint(
    pool: &PgPool,
    clock: &dyn Clock,
) -> Result<AuditCheckpoint, StorageError> {
    let now = clock.now();
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(7283001)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO olympus.audit_checkpoint (checkpoint_date,last_seq,last_hash,row_count,created_at) SELECT $1, COALESCE(max(seq),0), COALESCE((SELECT row_hash FROM olympus.audit_event ORDER BY seq DESC LIMIT 1),decode(repeat('00',32),'hex')), count(*), $2 FROM olympus.audit_event ON CONFLICT (checkpoint_date) DO NOTHING")
        .bind(now.date_naive()).bind(now).execute(&mut *tx).await?;
    let row = sqlx::query("SELECT checkpoint_date,last_seq,last_hash,row_count,created_at FROM olympus.audit_checkpoint WHERE checkpoint_date=$1").bind(now.date_naive()).fetch_one(&mut *tx).await?;
    let result = AuditCheckpoint {
        checkpoint_date: row.try_get(0)?,
        last_seq: row.try_get(1)?,
        last_hash: row.try_get(2)?,
        row_count: row.try_get(3)?,
        created_at: row.try_get(4)?,
    };
    tx.commit().await?;
    Ok(result)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditFailure {
    RowHashMismatch,
    ChainBroken,
    CheckpointMismatch,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditVerification {
    Ok {
        rows: i64,
        last_seq: i64,
    },
    Tampered {
        first_bad_seq: Option<i64>,
        failure: AuditFailure,
    },
}
pub async fn verify(
    pool: &PgPool,
    checkpoint_date: NaiveDate,
) -> Result<AuditVerification, StorageError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let cp = sqlx::query("SELECT last_seq,last_hash,row_count FROM olympus.audit_checkpoint WHERE checkpoint_date=$1").bind(checkpoint_date).fetch_one(&mut *tx).await?;
    let last_seq: i64 = cp.try_get(0)?;
    let last_hash: Vec<u8> = cp.try_get(1)?;
    let count: i64 = cp.try_get(2)?;
    let rows = sqlx::query("SELECT seq,row_hash,prev_hash,olympus.audit_hash(prev_hash,seq,id,project_id,actor,event_name,schema_version,payload,occurred_at) AS calc,lag(row_hash) OVER (ORDER BY seq) AS expected_prev FROM olympus.audit_event WHERE seq <= $1 ORDER BY seq").bind(last_seq).fetch_all(&mut *tx).await?;
    let mut actual_hash = vec![0u8; 32];
    for row in &rows {
        let seq: i64 = row.try_get("seq")?;
        let hash: Vec<u8> = row.try_get("row_hash")?;
        let prev: Vec<u8> = row.try_get("prev_hash")?;
        let calc: Vec<u8> = row.try_get("calc")?;
        let expected: Option<Vec<u8>> = row.try_get("expected_prev")?;
        if hash != calc {
            return Ok(AuditVerification::Tampered {
                first_bad_seq: Some(seq),
                failure: AuditFailure::RowHashMismatch,
            });
        }
        if prev != expected.unwrap_or_else(|| vec![0; 32]) {
            return Ok(AuditVerification::Tampered {
                first_bad_seq: Some(seq),
                failure: AuditFailure::ChainBroken,
            });
        }
        actual_hash = hash;
    }
    if rows.len() as i64 != count || actual_hash != last_hash {
        return Ok(AuditVerification::Tampered {
            first_bad_seq: None,
            failure: AuditFailure::CheckpointMismatch,
        });
    }
    tx.commit().await?;
    Ok(AuditVerification::Ok {
        rows: count,
        last_seq,
    })
}
