//! SQL of the writes: a verdict, or the finding of a blocked verification.

use chrono::{DateTime, Utc};
use olympus_app::{
    execution::Claim,
    verification::ports::{Inserted, NewFinding, VerificationLedgerError},
};
use olympus_domain::{
    domain::actor::Actor,
    evidence::{VerdictOutcome, VerdictRow},
    ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, TaskId},
};
use serde_json::json;
use sqlx::{PgConnection, Postgres, Row, Transaction, postgres::PgRow, types::Json};

use super::{PgVerificationLedger, adapter};
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
    tools::{claim_is_live, lock_claim},
};

pub(super) fn decode(row: &PgRow) -> Result<VerdictRow, sqlx::Error> {
    let outcome = match row.try_get::<&str, _>("outcome")? {
        "pass" => VerdictOutcome::Pass,
        "fail" => VerdictOutcome::Fail,
        "environment" => VerdictOutcome::Environment,
        other => {
            return Err(sqlx::Error::Decode(
                format!("unknown verdict outcome {other:?}").into(),
            ));
        }
    };
    let Json(checks) = row.try_get("checks")?;
    let Json(qa_check_manifest) = row.try_get("qa_check_manifest")?;
    Ok(VerdictRow {
        id: row.try_get("id")?,
        project_id: ProjectId(row.try_get("project_id")?),
        run_id: RunId(row.try_get("run_id")?),
        task_id: TaskId(row.try_get("task_id")?),
        step_id: StepId(row.try_get("step_id")?),
        attempt_id: AttemptId(row.try_get("attempt_id")?),
        analyst_brief_id: row.try_get("analyst_brief_id")?,
        brief_revision: row.try_get("brief_revision")?,
        base_sha: row.try_get("base_sha")?,
        developer_sha: row.try_get("developer_sha")?,
        qa_sha: row.try_get("qa_sha")?,
        parent_composed_sha: row.try_get("parent_composed_sha")?,
        composed_commit_sha: row.try_get("composed_commit_sha")?,
        composed_tree_sha: row.try_get("composed_tree_sha")?,
        outcome,
        runner_environment: row.try_get("runner_environment")?,
        checks,
        qa_check_manifest,
        evidence_artifact_id: ArtifactId(row.try_get("evidence_artifact_id")?),
    })
}

/// Locks the run, which holds off a new brief, then the step, and requires a live claim.
/// Returns the time of the write.
async fn lock_live(
    ledger: &PgVerificationLedger,
    tx: &mut Transaction<'_, Postgres>,
    claim: &Claim,
) -> Result<DateTime<Utc>, VerificationLedgerError> {
    sqlx::query("SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2 FOR NO KEY UPDATE")
        .bind(claim.run_id.as_uuid())
        .bind(claim.project_id.as_uuid())
        .execute(&mut **tx)
        .await
        .map_err(adapter)?;
    lock_claim(tx, claim).await.map_err(adapter)?;
    let now = ledger.clock.now();
    if claim_is_live(tx, claim, now).await.map_err(adapter)? {
        Ok(now)
    } else {
        Err(VerificationLedgerError::LeaseLost)
    }
}

/// The rules of an insert that depend on what is stored. `None` allows the row.
async fn refusal(
    conn: &mut PgConnection,
    row: &VerdictRow,
) -> Result<Option<Inserted>, VerificationLedgerError> {
    let current: Option<(uuid::Uuid, i32)> = sqlx::query_as(
        "SELECT id,revision FROM olympus.analyst_brief WHERE run_id=$1 \
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(row.run_id.as_uuid())
    .fetch_optional(&mut *conn)
    .await
    .map_err(adapter)?;
    if let Some((id, current_revision)) = current
        && id != row.analyst_brief_id
    {
        return Err(VerificationLedgerError::StaleCriteria { current_revision });
    }
    let stored = sqlx::query(
        "SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND analyst_brief_id=$2 \
         AND developer_sha=$3 AND qa_sha=$4 AND outcome<>'environment'",
    )
    .bind(row.run_id.as_uuid())
    .bind(row.analyst_brief_id)
    .bind(&row.developer_sha)
    .bind(&row.qa_sha)
    .fetch_optional(&mut *conn)
    .await
    .map_err(adapter)?;
    if let Some(stored) = stored {
        return Ok(Some(Inserted::Existing(decode(&stored).map_err(adapter)?)));
    }
    let newest: Option<String> = sqlx::query_scalar(
        "SELECT composed_commit_sha FROM olympus.verification_verdict WHERE run_id=$1 \
         ORDER BY seq DESC LIMIT 1",
    )
    .bind(row.run_id.as_uuid())
    .fetch_optional(conn)
    .await
    .map_err(adapter)?;
    if newest != row.parent_composed_sha {
        return Err(VerificationLedgerError::Raced);
    }
    Ok(None)
}

impl PgVerificationLedger {
    pub(super) async fn store(
        &self,
        actor: &Actor,
        claim: &Claim,
        mut row: VerdictRow,
    ) -> Result<Inserted, VerificationLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        let now = lock_live(self, &mut tx, claim).await?;
        if let Some(stored) = refusal(&mut tx, &row).await? {
            return Ok(stored);
        }
        row.id = new_id();
        let inserted = sqlx::query(
            "INSERT INTO olympus.verification_verdict (id,project_id,run_id,step_id,attempt_id,\
             task_id,analyst_brief_id,brief_revision,base_sha,developer_sha,qa_sha,\
             parent_composed_sha,composed_commit_sha,composed_tree_sha,outcome,\
             runner_environment,checks,qa_check_manifest,evidence_artifact_id,evidence_sha256,\
             created_by,created_at) \
             SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,a.id,\
             a.sha256,$20,$21 FROM olympus.artifact a WHERE a.id=$19 AND a.project_id=$2",
        )
        .bind(row.id)
        .bind(row.project_id.as_uuid())
        .bind(row.run_id.as_uuid())
        .bind(row.step_id.as_uuid())
        .bind(row.attempt_id.as_uuid())
        .bind(row.task_id.as_uuid())
        .bind(row.analyst_brief_id)
        .bind(row.brief_revision)
        .bind(&row.base_sha)
        .bind(&row.developer_sha)
        .bind(&row.qa_sha)
        .bind(&row.parent_composed_sha)
        .bind(&row.composed_commit_sha)
        .bind(&row.composed_tree_sha)
        .bind(row.outcome.as_str())
        .bind(&row.runner_environment)
        .bind(Json(&row.checks))
        .bind(Json(&row.qa_check_manifest))
        .bind(row.evidence_artifact_id.as_uuid())
        .bind(actor.as_history_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?
        .rows_affected();
        if inserted != 1 {
            return Err(adapter(sqlx::Error::RowNotFound));
        }
        let event = NewHistory {
            project_id: row.project_id,
            run_id: row.run_id,
            step_id: Some(row.step_id),
            attempt_id: Some(row.attempt_id),
            event_name: "evidence.verdict.recorded",
            from_status: None,
            to_status: None,
            cause: None,
            actor: actor.clone(),
            payload: json!({
                "schema_version": 1,
                "verdict_id": row.id,
                "outcome": row.outcome.as_str(),
                "developer_sha": row.developer_sha,
                "qa_sha": row.qa_sha,
                "composed_commit_sha": row.composed_commit_sha,
                "composed_tree_sha": row.composed_tree_sha,
            }),
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(Inserted::New(row))
    }

    pub(super) async fn find_once(
        &self,
        claim: &Claim,
        finding: NewFinding,
    ) -> Result<(), VerificationLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        let now = lock_live(self, &mut tx, claim).await?;
        sqlx::query(
            "INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,\
             summary,detail,created_at) \
             SELECT $1,$2,$3,$4,$5,$6,'blocking'::olympus.finding_severity,\
             'paired verification blocked',$7,$8 WHERE NOT EXISTS \
             (SELECT 1 FROM olympus.finding WHERE attempt_id=$5 AND kind=$6)",
        )
        .bind(new_id())
        .bind(claim.project_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(claim.attempt_id.as_uuid())
        .bind(finding.kind)
        .bind(finding.detail)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?;
        tx.commit().await.map_err(adapter)
    }
}
