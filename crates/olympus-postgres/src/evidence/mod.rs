//! PostgreSQL ledger of the verdicts of composed commits.

use async_trait::async_trait;
use olympus_app::{
    execution::Claim,
    verification::ports::{
        CurrentBrief, Inserted, NewFinding, NewVerdict, VerificationInputs, VerificationLedger,
        VerificationLedgerError,
    },
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    evidence::VerdictRow,
    ids::{ArtifactId, ProjectId, RunId, TaskId},
};
use sqlx::{PgPool, Row, postgres::PgRow};
use uuid::Uuid;

mod verdict;

/// Implements [`VerificationLedger`] on one pool.
pub struct PgVerificationLedger {
    pool: PgPool,
    clock: SharedClock,
}

impl PgVerificationLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }

    /// The highest revision of the brief of the run and what each role pinned last.
    async fn current_brief(&self, run: RunId) -> Result<Option<CurrentBrief>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT b.id,b.revision,c.artifact_id,c.content_sha256 FROM olympus.analyst_brief b \
             JOIN olympus.context_pack c ON c.id=b.context_pack_id AND c.project_id=b.project_id \
             WHERE b.run_id=$1 ORDER BY b.revision DESC LIMIT 1",
        )
        .bind(run.as_uuid())
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else { return Ok(None) };
        let digest: Vec<u8> = row.try_get("content_sha256")?;
        Ok(Some(CurrentBrief {
            id: row.try_get("id")?,
            revision: row.try_get("revision")?,
            pack_artifact_id: ArtifactId::from_uuid(row.try_get("artifact_id")?),
            pack_sha256: digest
                .try_into()
                .map_err(|_| sqlx::Error::Decode("a digest is not 32 bytes".into()))?,
            developer_pin: self.pinned_brief(run, "developer").await?,
            qa_pin: self.pinned_brief(run, "qa").await?,
        }))
    }

    async fn pinned_brief(&self, run: RunId, role: &str) -> Result<Option<Uuid>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT brief_id FROM olympus.attempt_input_pin WHERE run_id=$1 AND role=$2 \
             ORDER BY pinned_at DESC,attempt_id DESC LIMIT 1",
        )
        .bind(run.as_uuid())
        .bind(role)
        .fetch_optional(&self.pool)
        .await
    }

    async fn read_inputs(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<VerificationInputs>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT p.slug,r.task_id,t.task_key,r.source_revision FROM olympus.run r \
             JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id \
             JOIN olympus.project p ON p.id=r.project_id WHERE r.project_id=$1 AND r.id=$2",
        )
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else { return Ok(None) };
        Ok(Some(VerificationInputs {
            project_slug: row.try_get("slug")?,
            task_id: TaskId(row.try_get("task_id")?),
            task_key: row.try_get("task_key")?,
            source_revision: row.try_get("source_revision")?,
            brief: self.current_brief(run).await?,
        }))
    }
}

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> VerificationLedgerError {
    VerificationLedgerError::Adapter(Box::new(error))
}

fn decoded(rows: &[PgRow]) -> Result<Vec<VerdictRow>, VerificationLedgerError> {
    rows.iter()
        .map(|row| verdict::decode(row).map_err(adapter))
        .collect()
}

#[async_trait]
impl VerificationLedger for PgVerificationLedger {
    async fn inputs(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<VerificationInputs>, VerificationLedgerError> {
        self.read_inputs(project, run).await.map_err(adapter)
    }

    async fn for_inputs(
        &self,
        run: RunId,
        brief: Uuid,
        developer_sha: &str,
        qa_sha: &str,
    ) -> Result<Option<VerdictRow>, VerificationLedgerError> {
        let row = sqlx::query(
            "SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND analyst_brief_id=$2 \
             AND developer_sha=$3 AND qa_sha=$4 \
             ORDER BY (outcome='environment'),seq DESC LIMIT 1",
        )
        .bind(run.as_uuid())
        .bind(brief)
        .bind(developer_sha)
        .bind(qa_sha)
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?;
        row.map(|row| verdict::decode(&row).map_err(adapter))
            .transpose()
    }

    async fn by_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<VerdictRow>, VerificationLedgerError> {
        let rows = sqlx::query(
            "SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND project_id=$2 \
             ORDER BY seq DESC",
        )
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?;
        decoded(&rows)
    }

    async fn get(
        &self,
        project: ProjectId,
        id: Uuid,
    ) -> Result<Option<VerdictRow>, VerificationLedgerError> {
        let row =
            sqlx::query("SELECT * FROM olympus.verification_verdict WHERE id=$1 AND project_id=$2")
                .bind(id)
                .bind(project.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(adapter)?;
        row.map(|row| verdict::decode(&row).map_err(adapter))
            .transpose()
    }

    async fn insert(
        &self,
        actor: &Actor,
        claim: &Claim,
        new: NewVerdict,
    ) -> Result<Inserted, VerificationLedgerError> {
        self.store(actor, claim, new.row).await
    }

    async fn record_finding(
        &self,
        claim: &Claim,
        finding: NewFinding,
    ) -> Result<(), VerificationLedgerError> {
        self.find_once(claim, finding).await
    }

    async fn open_integration_push(
        &self,
        run: RunId,
    ) -> Result<Vec<String>, VerificationLedgerError> {
        sqlx::query_scalar(
            "SELECT request->'operation'->>'head_sha' FROM olympus.tool_call WHERE run_id=$1 \
             AND role='integration' AND operation='git_push' AND state IN ('accepted','performing')",
        )
        .bind(run.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)
    }
}
