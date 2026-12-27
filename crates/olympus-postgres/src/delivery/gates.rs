//! PostgreSQL adapter of [`GateLedger`].

use async_trait::async_trait;
use olympus_app::{
    delivery::ports::{
        DeliveryLedgerError, GateLedger, NewDecision, NewQaReview, QaReview, ReviewError,
    },
    execution::Claim,
};
use olympus_domain::{
    delivery::{FailureCategory, GateDecision, Route},
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
};
use serde_json::json;
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::ledger::{PgDeliveryLedger, adapter, insert_blocker};
use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
    tools::{claim_is_live, lock_claim},
};

const RATIONALE_CHARS: std::ops::RangeInclusive<usize> = 10..=1000;

fn review_failure(error: impl std::error::Error + Send + Sync + 'static) -> ReviewError {
    ReviewError::Ledger(Box::new(error))
}

fn review_row(row: &PgRow) -> Result<QaReview, sqlx::Error> {
    Ok(QaReview {
        id: row.try_get("id")?,
        run_id: RunId::from_uuid(row.try_get("run_id")?),
        verdict_id: row.try_get("verdict_id")?,
        reviewer_attempt: AttemptId::from_uuid(row.try_get("reviewer_attempt_id")?),
        approved: row.try_get("approved")?,
        rationale: row.try_get("rationale")?,
    })
}

async fn find_review(
    conn: &mut PgConnection,
    verdict: Uuid,
) -> Result<Option<QaReview>, sqlx::Error> {
    sqlx::query(
        "SELECT id,run_id,verdict_id,reviewer_attempt_id,approved,rationale \
         FROM olympus.qa_check_review WHERE verdict_id=$1",
    )
    .bind(verdict)
    .fetch_optional(conn)
    .await?
    .map(|row| review_row(&row))
    .transpose()
}

/// Whether the Job of the attempt got the evidence of the verdict as an input.
pub(super) async fn was_given(
    conn: &mut PgConnection,
    attempt: AttemptId,
    verdict: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.agent_job j \
         JOIN olympus.verification_verdict v ON v.evidence_artifact_id = ANY(j.input_artifact_ids) \
         WHERE j.attempt_id=$1 AND v.id=$2)",
    )
    .bind(attempt.as_uuid())
    .bind(verdict)
    .fetch_one(conn)
    .await
}

async fn find_decision(
    conn: &mut PgConnection,
    step: StepId,
) -> Result<Option<GateDecision>, DeliveryLedgerError> {
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT route,category FROM olympus.rework_decision WHERE gate_step_id=$1")
            .bind(step.as_uuid())
            .fetch_optional(conn)
            .await
            .map_err(adapter)?;
    let Some((route, category)) = row else {
        return Ok(None);
    };
    let route = Route::from_column(&route).ok_or_else(|| {
        DeliveryLedgerError::Adapter("a stored decision has an unknown route".into())
    })?;
    Ok(Some(GateDecision {
        result: route.result(),
        route,
        category: category.as_deref().and_then(FailureCategory::from_column),
        finding: route.finding(),
    }))
}

#[async_trait]
impl GateLedger for PgDeliveryLedger {
    async fn scope_change_requested(&self, run: RunId) -> Result<bool, DeliveryLedgerError> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.finding WHERE run_id=$1 \
             AND kind='scope_change_requested' AND detail ? 'agent')",
        )
        .bind(run.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)
    }

    async fn review(&self, verdict: Uuid) -> Result<Option<QaReview>, DeliveryLedgerError> {
        let mut conn = self.pool.acquire().await.map_err(adapter)?;
        find_review(&mut conn, verdict).await.map_err(adapter)
    }

    async fn record_qa_review(
        &self,
        actor: &Actor,
        run: RunId,
        reviewer_attempt: AttemptId,
        review: NewQaReview,
    ) -> Result<QaReview, ReviewError> {
        let mut tx = self.pool.begin().await.map_err(review_failure)?;
        let oracle: Option<Uuid> = sqlx::query_scalar(
            "SELECT s.project_id FROM olympus.attempt a JOIN olympus.step s ON s.id=a.step_id \
             WHERE a.id=$1 AND s.run_id=$2 AND s.node_key='oracle_review' \
             AND a.status IN ('started','succeeded')",
        )
        .bind(reviewer_attempt.as_uuid())
        .bind(run.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(review_failure)?;
        let project = ProjectId::from_uuid(oracle.ok_or(ReviewError::NotOracle)?);
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.verification_verdict \
             WHERE id=$1 AND run_id=$2)",
        )
        .bind(review.verdict_id)
        .bind(run.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(review_failure)?;
        if !known {
            return Err(ReviewError::UnknownVerdict);
        }
        if !was_given(&mut tx, reviewer_attempt, review.verdict_id)
            .await
            .map_err(review_failure)?
        {
            return Err(ReviewError::VerdictNotGiven);
        }
        if !RATIONALE_CHARS.contains(&review.rationale.chars().count()) {
            return Err(ReviewError::RationaleLength);
        }
        let now = self.clock.now();
        let inserted = sqlx::query(
            "INSERT INTO olympus.qa_check_review (id,project_id,run_id,verdict_id,\
             reviewer_attempt_id,approved,rationale,recorded_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (verdict_id) DO NOTHING",
        )
        .bind(new_id())
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(review.verdict_id)
        .bind(reviewer_attempt.as_uuid())
        .bind(review.approved)
        .bind(&review.rationale)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(review_failure)?
        .rows_affected();
        let stored = find_review(&mut tx, review.verdict_id)
            .await
            .map_err(review_failure)?
            .ok_or(ReviewError::UnknownVerdict)?;
        if inserted > 0 {
            // Last, because the audit log takes a global lock until the commit.
            let event = NewAudit {
                project_id: Some(project),
                actor: actor.clone(),
                event_name: "delivery.qa_review.recorded",
                payload: json!({
                    "schema_version": 1,
                    "run_id": run,
                    "verdict_id": review.verdict_id,
                    "approved": review.approved,
                }),
                occurred_at: now,
            };
            audit::append(&mut tx, &event)
                .await
                .map_err(review_failure)?;
        }
        tx.commit().await.map_err(review_failure)?;
        Ok(stored)
    }

    async fn decision(&self, step: StepId) -> Result<Option<GateDecision>, DeliveryLedgerError> {
        let mut conn = self.pool.acquire().await.map_err(adapter)?;
        find_decision(&mut conn, step).await
    }

    async fn record_decision(
        &self,
        claim: &Claim,
        new: NewDecision,
    ) -> Result<GateDecision, DeliveryLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_claim(&mut tx, claim).await.map_err(adapter)?;
        if let Some(stored) = find_decision(&mut tx, claim.step_id).await? {
            return Ok(stored);
        }
        let now = self.clock.now();
        if !claim_is_live(&mut tx, claim, now).await.map_err(adapter)? {
            return Err(DeliveryLedgerError::LeaseLost);
        }
        let decision = new.decision;
        sqlx::query(
            "INSERT INTO olympus.rework_decision (id,project_id,run_id,gate_step_id,node_key,\
             verdict_id,category,route,reason,review_id,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(new_id())
        .bind(claim.project_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(&claim.node_key)
        .bind(new.verdict_id)
        .bind(decision.category.map(FailureCategory::as_str))
        .bind(decision.route.as_str())
        .bind(&new.reason)
        .bind(new.review_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?;
        if let Some(kind) = decision.finding {
            insert_blocker(&mut tx, claim, kind, new.finding_detail, now).await?;
        }
        tx.commit().await.map_err(adapter)?;
        Ok(decision)
    }

    async fn attempt_ids(&self, run: RunId) -> Result<Vec<AttemptId>, DeliveryLedgerError> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT a.id FROM olympus.attempt a JOIN olympus.step s ON s.id=a.step_id \
             WHERE s.run_id=$1",
        )
        .bind(run.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?;
        Ok(ids.into_iter().map(AttemptId::from_uuid).collect())
    }
}
