//! PostgreSQL adapter of [`AgentLedger`].

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    artifacts::ArtifactView,
    delivery::ports::{
        AgentLedger, CiReceipt, DeliveryLedgerError, MAX_ATTEMPT_ARTIFACTS, NewQaReview,
        OutOfScope, ProjectRepository, RunFacts, StoredFinding,
    },
    execution::Claim,
};
use olympus_domain::{
    clock::SharedClock,
    delivery::CiConclusion,
    ids::{ArtifactId, RunId, TaskId},
    usage::quota_parked_ms,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};

use crate::{
    ids::new_id,
    tools::{claim_is_live, lock_claim},
};

/// Implements the ledgers of the agent delivery on one pool.
pub struct PgDeliveryLedger {
    pub(super) pool: PgPool,
    pub(super) clock: SharedClock,
}

impl PgDeliveryLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

pub(super) fn adapter(
    error: impl std::error::Error + Send + Sync + 'static,
) -> DeliveryLedgerError {
    DeliveryLedgerError::Adapter(Box::new(error))
}

/// The blocking finding of the control plane, once for each attempt and kind.
pub(super) async fn insert_blocker(
    conn: &mut PgConnection,
    claim: &Claim,
    kind: &str,
    detail: Value,
    now: DateTime<Utc>,
) -> Result<(), DeliveryLedgerError> {
    // A finding of an agent with the same kind must not stand in for this one.
    sqlx::query(
        "INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,\
         summary,detail,created_at) SELECT $1,$2,$3,$4,$5,$6,'blocking',$6,$7,$8 \
         WHERE NOT EXISTS (SELECT 1 FROM olympus.finding WHERE attempt_id=$5 AND kind=$6 \
         AND NOT detail ? 'agent')",
    )
    .bind(new_id())
    .bind(claim.project_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(claim.step_id.as_uuid())
    .bind(claim.attempt_id.as_uuid())
    .bind(kind)
    .bind(detail)
    .bind(now)
    .execute(conn)
    .await
    .map_err(adapter)?;
    Ok(())
}

fn decoded<T: DeserializeOwned>(value: Value) -> Result<T, DeliveryLedgerError> {
    serde_json::from_value(value).map_err(adapter)
}

fn run_facts(row: &PgRow, quota_parked_ms: u64) -> Result<RunFacts, DeliveryLedgerError> {
    let repository: Option<String> = row.try_get("repository").map_err(adapter)?;
    let repository = match repository {
        Some(repository) => Some(ProjectRepository {
            repository,
            ci_workflow: row.try_get("ci_workflow").map_err(adapter)?,
        }),
        None => None,
    };
    let wall: i64 = row.try_get("max_wall_clock_ms").map_err(adapter)?;
    Ok(RunFacts {
        project_slug: row.try_get("slug").map_err(adapter)?,
        task_id: TaskId(row.try_get("task_id").map_err(adapter)?),
        task_key: row.try_get("task_key").map_err(adapter)?,
        task_revision: row.try_get("task_revision").map_err(adapter)?,
        task_snapshot: row.try_get("task_snapshot").map_err(adapter)?,
        source_revision: row.try_get("source_revision").map_err(adapter)?,
        created_at: row.try_get("created_at").map_err(adapter)?,
        max_wall_clock_ms: u64::try_from(wall).map_err(adapter)?,
        quota_parked_ms,
        graph: decoded(row.try_get("graph").map_err(adapter)?)?,
        step_max_attempts: row.try_get("max_attempts").map_err(adapter)?,
        repository,
    })
}

fn view(row: &PgRow) -> Result<ArtifactView, sqlx::Error> {
    let digest: Vec<u8> = row.try_get("sha256")?;
    Ok(ArtifactView {
        id: ArtifactId::from_uuid(row.try_get("id")?),
        project_id: olympus_domain::ids::ProjectId::from_uuid(row.try_get("project_id")?),
        run_id: RunId::from_uuid(row.try_get("run_id")?),
        step_id: row
            .try_get::<Option<uuid::Uuid>, _>("step_id")?
            .map(olympus_domain::ids::StepId::from_uuid),
        attempt_id: row
            .try_get::<Option<uuid::Uuid>, _>("attempt_id")?
            .map(olympus_domain::ids::AttemptId::from_uuid),
        name: row.try_get("name")?,
        media_type: row.try_get("media_type")?,
        size_bytes: row.try_get("size_bytes")?,
        sha256: crate::encode_hex(digest),
        created_at: row.try_get("created_at")?,
    })
}

fn finding(row: &PgRow) -> Result<StoredFinding, DeliveryLedgerError> {
    let severity: String = row.try_get("severity").map_err(adapter)?;
    let detail: Value = row.try_get("detail").map_err(adapter)?;
    Ok(StoredFinding {
        kind: row.try_get("kind").map_err(adapter)?,
        severity: decoded(Value::String(severity))?,
        summary: row.try_get("summary").map_err(adapter)?,
        responsible: decoded(detail["responsible"].clone())?,
        detail: detail["agent"].clone(),
    })
}

#[async_trait]
impl AgentLedger for PgDeliveryLedger {
    async fn run_facts(&self, claim: &Claim) -> Result<RunFacts, DeliveryLedgerError> {
        let row = sqlx::query(
            "SELECT p.slug,r.task_id,t.task_key,r.task_revision,r.task_snapshot,\
             r.source_revision,r.created_at,\
             (r.budget->>'max_wall_clock_ms')::bigint AS max_wall_clock_ms,w.graph,\
             s.max_attempts,repo.repository,repo.ci_workflow \
             FROM olympus.run r \
             JOIN olympus.project p ON p.id=r.project_id \
             JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id \
             JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id \
             JOIN olympus.step s ON s.run_id=r.id AND s.id=$3 \
             LEFT JOIN olympus.project_repository repo ON repo.project_id=r.project_id \
             WHERE r.id=$1 AND r.project_id=$2",
        )
        .bind(claim.run_id.as_uuid())
        .bind(claim.project_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)?;
        // Only a quota park creates a `retry` timer. It lasts until it was due or ended.
        let parks: Vec<(DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
            "SELECT created_at,LEAST(due_at,COALESCE(fired_at,$3)) FROM olympus.timer \
             WHERE run_id=$1 AND project_id=$2 AND kind='retry'",
        )
        .bind(claim.run_id.as_uuid())
        .bind(claim.project_id.as_uuid())
        .bind(self.clock.now())
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?;
        run_facts(&row, quota_parked_ms(&parks))
    }

    async fn claim_live(&self, claim: &Claim) -> Result<bool, DeliveryLedgerError> {
        let mut conn = self.pool.acquire().await.map_err(adapter)?;
        claim_is_live(&mut conn, claim, self.clock.now())
            .await
            .map_err(adapter)
    }

    async fn record_blocker(
        &self,
        claim: &Claim,
        kind: &'static str,
        detail: Value,
    ) -> Result<(), DeliveryLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_claim(&mut tx, claim).await.map_err(adapter)?;
        let now = self.clock.now();
        if !claim_is_live(&mut tx, claim, now).await.map_err(adapter)? {
            return Err(DeliveryLedgerError::LeaseLost);
        }
        insert_blocker(&mut tx, claim, kind, detail, now).await?;
        if kind == "credential_isolation_required" {
            sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,cause,actor,payload,occurred_at) SELECT $1,$2,$3,$4,$5,'agent.dispatch.blocked',1,$6,$7,'{}',$8 WHERE NOT EXISTS (SELECT 1 FROM olympus.execution_history WHERE attempt_id=$5 AND cause=$6)")
                .bind(new_id()).bind(claim.project_id.as_uuid()).bind(claim.run_id.as_uuid())
                .bind(claim.step_id.as_uuid()).bind(claim.attempt_id.as_uuid()).bind(kind)
                .bind(olympus_domain::domain::actor::Actor::Orchestrator(claim.worker_id.clone()).as_history_string()).bind(now)
                .execute(&mut *tx).await.map_err(adapter)?;
        }
        tx.commit().await.map_err(adapter)
    }

    async fn attempt_artifacts(
        &self,
        claim: &Claim,
    ) -> Result<Vec<ArtifactView>, DeliveryLedgerError> {
        let rows = sqlx::query(
            "SELECT * FROM olympus.artifact WHERE attempt_id=$1 AND run_id=$2 AND project_id=$3 \
             ORDER BY created_at,id LIMIT $4",
        )
        .bind(claim.attempt_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(claim.project_id.as_uuid())
        .bind(i64::try_from(MAX_ATTEMPT_ARTIFACTS + 1).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?;
        rows.iter().map(|row| view(row).map_err(adapter)).collect()
    }

    async fn record_result(
        &self,
        claim: &Claim,
        findings: Vec<StoredFinding>,
        review: Option<NewQaReview>,
        out_of_scope: Vec<OutOfScope>,
    ) -> Result<(), DeliveryLedgerError> {
        self.store_result(claim, findings, review, out_of_scope)
            .await
    }

    async fn oracle_findings(&self, run: RunId) -> Result<Vec<StoredFinding>, DeliveryLedgerError> {
        let rows = sqlx::query(
            "SELECT f.kind,f.severity::text AS severity,f.summary,f.detail \
             FROM olympus.finding f JOIN olympus.attempt a ON a.id=f.attempt_id \
             WHERE f.detail ? 'agent' AND a.status='succeeded' AND a.step_id=\
             (SELECT id FROM olympus.step WHERE run_id=$1 AND node_key='oracle_review' \
             AND status='succeeded' ORDER BY iteration DESC LIMIT 1) \
             ORDER BY f.created_at,f.id",
        )
        .bind(run.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?;
        rows.iter().map(finding).collect()
    }

    async fn ci_receipt(&self, run: RunId) -> Result<Option<CiReceipt>, DeliveryLedgerError> {
        let detail: Option<Value> = sqlx::query_scalar(
            "SELECT c.detail FROM olympus.step_receipt c \
             JOIN olympus.attempt a ON a.id=c.attempt_id \
             WHERE a.status='succeeded' AND c.step_id=\
             (SELECT id FROM olympus.step WHERE run_id=$1 AND node_key='ci' \
             AND status='succeeded' ORDER BY iteration DESC LIMIT 1)",
        )
        .bind(run.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?;
        Ok(detail.and_then(|detail| {
            let conclusion = match detail["ci_conclusion"].as_str()? {
                "success" => CiConclusion::Success,
                "failure" => CiConclusion::Failure,
                _ => return None,
            };
            Some(CiReceipt {
                conclusion,
                head_sha: detail["head_sha"].as_str()?.to_owned(),
                checks: detail["checks"].clone(),
            })
        }))
    }
}
