//! PostgreSQL adapter of [`MergeLedger`].

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    delivery::{
        candidate::{MergeFacts, MergeLedger, MergeRecord, PullFacts},
        ports::DeliveryLedgerError,
    },
    execution::Claim,
};
use olympus_domain::ids::RunId;
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::ledger::{PgDeliveryLedger, adapter};
use crate::tools::{claim_is_live, lock_claim};

fn record(row: &PgRow) -> Result<MergeRecord, sqlx::Error> {
    Ok(MergeRecord {
        verdict_id: row.try_get("verdict_id")?,
        head_sha: row.try_get("head_sha")?,
        merged_sha: row.try_get("merged_sha")?,
        merged_tree_sha: row.try_get("merged_tree_sha")?,
        build_sent_at: row.try_get("build_sent_at")?,
        created_at: row.try_get("created_at")?,
    })
}

async fn stored(
    conn: &mut PgConnection,
    run: RunId,
) -> Result<Option<MergeRecord>, DeliveryLedgerError> {
    sqlx::query("SELECT * FROM olympus.candidate_merge WHERE run_id=$1")
        .bind(run.as_uuid())
        .fetch_optional(conn)
        .await
        .map_err(adapter)?
        .map(|row| record(&row).map_err(adapter))
        .transpose()
}

/// The claim is live and the run is not ending. The locks of the claim keep a cancellation
/// out until the transaction ends.
async fn writable(
    conn: &mut PgConnection,
    claim: &Claim,
    now: DateTime<Utc>,
) -> Result<(), DeliveryLedgerError> {
    lock_claim(conn, claim).await.map_err(adapter)?;
    let running: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.run WHERE id=$1 \
         AND status IN ('running','blocked'))",
    )
    .bind(claim.run_id.as_uuid())
    .fetch_one(&mut *conn)
    .await
    .map_err(adapter)?;
    if running && claim_is_live(conn, claim, now).await.map_err(adapter)? {
        Ok(())
    } else {
        Err(DeliveryLedgerError::LeaseLost)
    }
}

#[async_trait]
impl MergeLedger for PgDeliveryLedger {
    async fn facts(&self, claim: &Claim) -> Result<MergeFacts, DeliveryLedgerError> {
        let row = sqlx::query(
            "SELECT repo.auto_merge,ARRAY(SELECT DISTINCT t.source_workflow \
             FROM olympus.release_target t WHERE t.project_id=repo.project_id \
             AND t.source_repository=repo.repository) AS source_workflows,\
             pr.number,pr.flagged_paths,pr.flagged_head_sha \
             FROM olympus.project_repository repo \
             LEFT JOIN olympus.pull_request pr ON pr.project_id=repo.project_id \
             AND pr.run_id=$2 AND pr.role='integration' AND pr.repository=repo.repository \
             WHERE repo.project_id=$1",
        )
        .bind(claim.project_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)?;
        let pull = match row.try_get::<Option<i32>, _>("number").map_err(adapter)? {
            Some(number) => Some(PullFacts {
                number,
                flagged_paths: row.try_get("flagged_paths").map_err(adapter)?,
                flagged_head_sha: row.try_get("flagged_head_sha").map_err(adapter)?,
            }),
            None => None,
        };
        Ok(MergeFacts {
            auto_merge: row.try_get("auto_merge").map_err(adapter)?,
            source_workflows: row.try_get("source_workflows").map_err(adapter)?,
            pull,
        })
    }

    async fn record(&self, run: RunId) -> Result<Option<MergeRecord>, DeliveryLedgerError> {
        let mut conn = self.pool.acquire().await.map_err(adapter)?;
        stored(&mut conn, run).await
    }

    async fn open(
        &self,
        claim: &Claim,
        verdict_id: Uuid,
        head_sha: &str,
    ) -> Result<MergeRecord, DeliveryLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_claim(&mut tx, claim).await.map_err(adapter)?;
        let now = self.clock.now();
        if !claim_is_live(&mut tx, claim, now).await.map_err(adapter)? {
            return Err(DeliveryLedgerError::LeaseLost);
        }
        sqlx::query(
            "INSERT INTO olympus.candidate_merge (run_id,project_id,verdict_id,head_sha,\
             created_at) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (run_id) DO NOTHING",
        )
        .bind(claim.run_id.as_uuid())
        .bind(claim.project_id.as_uuid())
        .bind(verdict_id)
        .bind(head_sha)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?;
        let record = stored(&mut tx, claim.run_id)
            .await?
            .ok_or_else(|| adapter(sqlx::Error::RowNotFound))?;
        tx.commit().await.map_err(adapter)?;
        Ok(record)
    }

    async fn own_merge(&self, run: RunId) -> Result<DateTime<Utc>, DeliveryLedgerError> {
        sqlx::query_scalar(
            "UPDATE olympus.candidate_merge SET merge_owned_at=COALESCE(merge_owned_at,$2) \
             WHERE run_id=$1 RETURNING merge_owned_at",
        )
        .bind(run.as_uuid())
        .bind(self.clock.now())
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)
    }

    async fn require_writable(&self, claim: &Claim) -> Result<(), DeliveryLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        writable(&mut tx, claim, self.clock.now()).await?;
        tx.commit().await.map_err(adapter)
    }

    async fn blocking_findings(
        &self,
        run: RunId,
        verdict_id: Uuid,
    ) -> Result<i64, DeliveryLedgerError> {
        // Olympus's own waits and refusals judge no code.
        sqlx::query_scalar(
            "SELECT count(*) FROM olympus.finding f \
             JOIN olympus.verification_verdict v ON v.id=$2 AND v.run_id=f.run_id \
             LEFT JOIN olympus.step s ON s.id=f.step_id \
             WHERE f.run_id=$1 AND f.severity='blocking' AND f.created_at>=v.created_at \
             AND (f.step_id IS NULL OR s.node_key NOT IN ('ci','merge','candidate'))",
        )
        .bind(run.as_uuid())
        .bind(verdict_id)
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)
    }

    async fn merged(
        &self,
        run: RunId,
        sha: &str,
        tree_sha: &str,
    ) -> Result<(), DeliveryLedgerError> {
        sqlx::query(
            "UPDATE olympus.candidate_merge SET merged_sha=$2,merged_tree_sha=$3 WHERE run_id=$1",
        )
        .bind(run.as_uuid())
        .bind(sha)
        .bind(tree_sha)
        .execute(&self.pool)
        .await
        .map(drop)
        .map_err(adapter)
    }

    async fn start_candidate(&self, run: RunId) -> Result<DateTime<Utc>, DeliveryLedgerError> {
        sqlx::query_scalar(
            "UPDATE olympus.candidate_merge \
             SET candidate_started_at=COALESCE(candidate_started_at,$2) WHERE run_id=$1 \
             RETURNING candidate_started_at",
        )
        .bind(run.as_uuid())
        .bind(self.clock.now())
        .fetch_one(&self.pool)
        .await
        .map_err(adapter)
    }

    async fn claim_build(&self, claim: &Claim) -> Result<bool, DeliveryLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        let now = self.clock.now();
        writable(&mut tx, claim, now).await?;
        let done = sqlx::query(
            "UPDATE olympus.candidate_merge SET build_sent_at=$2 \
             WHERE run_id=$1 AND build_sent_at IS NULL",
        )
        .bind(claim.run_id.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(done.rows_affected() == 1)
    }
}
