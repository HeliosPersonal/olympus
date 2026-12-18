use crate::{
    clock::Clock,
    domain::status::NodeKind,
    ids::{AttemptId, ProjectId, RunId, StepId, new_id},
};
use chrono::{DateTime, Duration, Utc};
use sqlx::{PgPool, Row};

#[derive(Debug, Clone)]
pub struct ClaimConfig {
    pub lease_ms: i64,
    pub heartbeat_ms: i64,
    pub reclaim_batch: i64,
    pub kinds: Vec<NodeKind>,
}
impl Default for ClaimConfig {
    fn default() -> Self {
        Self {
            lease_ms: 30_000,
            heartbeat_ms: 10_000,
            reclaim_batch: 50,
            kinds: vec![
                NodeKind::Agent,
                NodeKind::Llm,
                NodeKind::Gate,
                NodeKind::Human,
                NodeKind::Wait,
                NodeKind::Join,
                NodeKind::Operation,
            ],
        }
    }
}
impl ClaimConfig {
    pub fn validate(&self) -> Result<(), ClaimError> {
        if !(5_000..=600_000).contains(&self.lease_ms)
            || self.heartbeat_ms <= 0
            || self.heartbeat_ms > self.lease_ms / 3
            || !(1..=500).contains(&self.reclaim_batch)
            || self.kinds.is_empty()
        {
            return Err(ClaimError::InvalidConfig(
                "invalid claim configuration".into(),
            ));
        }
        Ok(())
    }
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, ClaimError> {
        let mut cfg = Self::default();
        for (key, value) in [
            ("OLYMPUS_CLAIM_LEASE_MS", &mut cfg.lease_ms),
            ("OLYMPUS_CLAIM_HEARTBEAT_MS", &mut cfg.heartbeat_ms),
        ] {
            if let Some(raw) = get(key) {
                *value = raw
                    .parse()
                    .map_err(|_| ClaimError::InvalidConfig(key.into()))?;
            }
        }
        cfg.validate()?;
        Ok(cfg)
    }
}
#[derive(Debug, Clone)]
pub struct Claim {
    pub step_id: StepId,
    pub run_id: RunId,
    pub project_id: ProjectId,
    pub node_key: String,
    pub node_kind: NodeKind,
    pub iteration: i32,
    pub attempt_id: AttemptId,
    pub attempt_no: i32,
    pub fencing_token: i64,
    pub worker_id: String,
    pub lease_expires_at: DateTime<Utc>,
}
#[derive(Debug, Clone)]
pub struct ClaimRef {
    pub step_id: StepId,
    pub fencing_token: i64,
}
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
impl From<sqlx::Error> for ClaimError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::Database(ref d) = e {
            if matches!(d.code().as_deref(), Some("55P03" | "57014")) {
                return Self::Timeout;
            }
        }
        Self::Database(e)
    }
}

pub async fn claim_next(
    pool: &PgPool,
    clock: &dyn Clock,
    worker_id: &str,
    cfg: &ClaimConfig,
) -> Result<Option<Claim>, ClaimError> {
    cfg.validate()?;
    let now = clock.now();
    let expires = now + Duration::milliseconds(cfg.lease_ms);
    let kinds: Vec<String> = cfg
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
    let row = sqlx::query("SELECT s.id, s.run_id, s.project_id, s.node_key, s.node_kind::text AS node_kind, s.iteration FROM olympus.step s JOIN olympus.run r ON r.id = s.run_id AND r.project_id = s.project_id WHERE s.status = 'ready' AND s.available_at <= $1 AND s.node_kind::text = ANY($2) AND r.status = 'running' ORDER BY s.available_at, s.id FOR UPDATE OF s SKIP LOCKED LIMIT 1").bind(now).bind(&kinds).fetch_optional(&mut *tx).await?;
    let Some(row) = row else {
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
    let updated = sqlx::query("UPDATE olympus.step SET status = 'claimed', fencing_token = fencing_token + 1, lease_owner = $2, lease_expires_at = $3, attempt_count = attempt_count + 1, updated_at = $4 WHERE id = $1 RETURNING fencing_token, attempt_count").bind(step_id).bind(worker_id).bind(expires).bind(now).fetch_one(&mut *tx).await?;
    let fencing_token: i64 = updated.try_get("fencing_token")?;
    let attempt_no: i32 = updated.try_get("attempt_count")?;
    let attempt_id = AttemptId(new_id());
    sqlx::query("INSERT INTO olympus.attempt (id, project_id, run_id, step_id, attempt_no, iteration, fencing_token, worker_id, status, started_at, lease_expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9,$10)").bind(attempt_id).bind(project_id).bind(run_id).bind(step_id).bind(attempt_no).bind(iteration).bind(fencing_token).bind(worker_id).bind(now).bind(expires).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, attempt_id, event_name, schema_version, from_status, to_status, actor, payload, occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.claimed',1,'ready','claimed',$6,$7,$8)").bind(new_id()).bind(project_id).bind(run_id).bind(step_id).bind(attempt_id).bind(format!("orchestrator:{worker_id}")).bind(serde_json::json!({"schema_version":1,"fencing_token":fencing_token,"attempt_no":attempt_no,"lease_expires_at":expires})).bind(now).execute(&mut *tx).await?;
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
