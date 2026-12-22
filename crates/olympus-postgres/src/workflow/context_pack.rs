//! PostgreSQL record of context packs and rejected submissions. Brief SQL is in `analyst_brief`.

use std::collections::BTreeSet;

use async_trait::async_trait;
use olympus_app::workflow::ledger::{
    AnalystBriefRow, BriefLedger, ContextPackRow, LedgerError, NewBrief, NewContextPack, Rejection,
    RunInputs,
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ArtifactId, AttemptId, ProjectId, RunId},
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use super::analyst_brief;
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
};

const MAX_MESSAGE_CHARS: usize = 500;
const MAX_DETAIL_ERRORS: usize = 20;

pub struct PgBriefLedger {
    pub(crate) pool: PgPool,
    pub(crate) clock: SharedClock,
}

impl PgBriefLedger {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

pub(crate) fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> LedgerError {
    LedgerError::Adapter(Box::new(error))
}

/// Serializes the writers of one run until the transaction ends.
pub(crate) async fn lock_run(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT id FROM olympus.run WHERE id=$1 AND project_id=$2 FOR UPDATE")
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await?;
    Ok(())
}

pub(crate) fn digest(row: &PgRow, column: &str) -> Result<[u8; 32], sqlx::Error> {
    row.try_get::<Vec<u8>, _>(column)?
        .try_into()
        .map_err(|_| sqlx::Error::Decode("a sha256 has 32 bytes".into()))
}

/// The `sha256` the artifact catalog computed from the stored bytes.
pub(crate) async fn artifact_sha256(
    conn: &mut PgConnection,
    project: ProjectId,
    artifact: ArtifactId,
) -> Result<[u8; 32], sqlx::Error> {
    let row = sqlx::query("SELECT sha256 FROM olympus.artifact WHERE id=$1 AND project_id=$2")
        .bind(artifact.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await?;
    digest(&row, "sha256")
}

fn pack_row(row: &PgRow) -> Result<ContextPackRow, sqlx::Error> {
    Ok(ContextPackRow {
        id: row.try_get("id")?,
        project_id: ProjectId::from_uuid(row.try_get("project_id")?),
        run_id: RunId::from_uuid(row.try_get("run_id")?),
        revision: row.try_get("revision")?,
        source_revision: row.try_get("source_revision")?,
        artifact_id: ArtifactId::from_uuid(row.try_get("artifact_id")?),
        content_sha256: digest(row, "content_sha256")?,
    })
}

async fn highest_pack_revision(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<Option<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT max(revision) FROM olympus.context_pack WHERE run_id=$1 AND project_id=$2",
    )
    .bind(run.as_uuid())
    .bind(project.as_uuid())
    .fetch_one(conn)
    .await
}

#[async_trait]
impl BriefLedger for PgBriefLedger {
    async fn run_inputs(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunInputs>, LedgerError> {
        let row: Option<(String, Uuid, i32)> = sqlx::query_as(
            "SELECT source_revision,task_id,task_revision FROM olympus.run WHERE id=$1 AND project_id=$2",
        )
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?;
        Ok(
            row.map(|(source_revision, task_id, task_revision)| RunInputs {
                source_revision,
                task_id,
                task_revision,
            }),
        )
    }

    async fn existing_refs(
        &self,
        project: ProjectId,
        findings: &[Uuid],
        tasks: &[Uuid],
    ) -> Result<(BTreeSet<Uuid>, BTreeSet<Uuid>), LedgerError> {
        let findings: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM olympus.finding WHERE project_id=$1 AND id = ANY($2)",
        )
        .bind(project.as_uuid())
        .bind(findings)
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?;
        let tasks: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM olympus.task WHERE project_id=$1 AND id = ANY($2)")
                .bind(project.as_uuid())
                .bind(tasks)
                .fetch_all(&self.pool)
                .await
                .map_err(adapter)?;
        Ok((findings.into_iter().collect(), tasks.into_iter().collect()))
    }

    async fn pack(
        &self,
        project: ProjectId,
        run: RunId,
        id: Uuid,
    ) -> Result<Option<ContextPackRow>, LedgerError> {
        sqlx::query(
            "SELECT * FROM olympus.context_pack WHERE id=$1 AND run_id=$2 AND project_id=$3",
        )
        .bind(id)
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?
        .map(|row| pack_row(&row).map_err(adapter))
        .transpose()
    }

    async fn pack_for_run(
        &self,
        project: ProjectId,
        run: RunId,
        source_revision: &str,
    ) -> Result<Option<ContextPackRow>, LedgerError> {
        sqlx::query("SELECT * FROM olympus.context_pack WHERE run_id=$1 AND project_id=$2 AND source_revision=$3 ORDER BY revision DESC LIMIT 1")
            .bind(run.as_uuid())
            .bind(project.as_uuid())
            .bind(source_revision)
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)?
            .map(|row| pack_row(&row).map_err(adapter))
            .transpose()
    }

    async fn latest_pack_revision(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<i32>, LedgerError> {
        let mut conn = self.pool.acquire().await.map_err(adapter)?;
        highest_pack_revision(&mut conn, project, run)
            .await
            .map_err(adapter)
    }

    async fn current_brief(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<AnalystBriefRow>, LedgerError> {
        let mut conn = self.pool.acquire().await.map_err(adapter)?;
        analyst_brief::current(&mut conn, project, run)
            .await
            .map_err(adapter)
    }

    async fn accept_pack(
        &self,
        actor: &Actor,
        new: NewContextPack,
    ) -> Result<ContextPackRow, LedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_run(&mut tx, new.project_id, new.run_id)
            .await
            .map_err(adapter)?;
        let current = highest_pack_revision(&mut tx, new.project_id, new.run_id)
            .await
            .map_err(adapter)?
            .unwrap_or(0);
        if new.revision != current + 1 {
            return Err(LedgerError::RevisionTaken { current });
        }
        let row = ContextPackRow {
            id: new_id(),
            project_id: new.project_id,
            run_id: new.run_id,
            revision: new.revision,
            source_revision: new.doc.source_revision.clone(),
            artifact_id: new.artifact_id,
            content_sha256: artifact_sha256(&mut tx, new.project_id, new.artifact_id)
                .await
                .map_err(adapter)?,
        };
        let summary = json!({
            "files": new.doc.files.len(),
            "conventions": new.doc.conventions.len(),
            "test_commands": new.doc.test_commands.len(),
        });
        let now = self.clock.now();
        sqlx::query("INSERT INTO olympus.context_pack (id,project_id,run_id,revision,source_revision,artifact_id,content_sha256,explorer_attempt_id,summary,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
            .bind(row.id)
            .bind(row.project_id.as_uuid())
            .bind(row.run_id.as_uuid())
            .bind(row.revision)
            .bind(&row.source_revision)
            .bind(row.artifact_id.as_uuid())
            .bind(row.content_sha256.as_slice())
            .bind(new.explorer_attempt_id.map(|id| id.as_uuid()))
            .bind(summary)
            .bind(actor.as_history_string())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let event = NewHistory {
            project_id: row.project_id,
            run_id: row.run_id,
            step_id: None,
            attempt_id: new.explorer_attempt_id,
            event_name: "workflow.context_pack.accepted",
            from_status: None,
            to_status: None,
            cause: None,
            actor: actor.clone(),
            payload: json!({
                "schema_version": 1,
                "context_pack_id": row.id,
                "revision": row.revision,
                "source_revision": row.source_revision,
                "files": new.doc.files.len(),
            }),
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(row)
    }

    async fn accept_brief(
        &self,
        actor: &Actor,
        new: NewBrief,
    ) -> Result<AnalystBriefRow, LedgerError> {
        analyst_brief::accept(self, actor, new).await
    }

    async fn record_rejection(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        attempt: Option<AttemptId>,
        rejection: Rejection,
    ) -> Result<(), LedgerError> {
        let (kind, event_name, errors): (_, _, Vec<String>) = match rejection {
            Rejection::ContextPack(errors) => (
                "context_pack_rejected",
                "workflow.context_pack.rejected",
                errors.iter().map(ToString::to_string).collect(),
            ),
            Rejection::Brief(errors) => (
                "brief_rejected",
                "workflow.brief.rejected",
                errors.iter().map(ToString::to_string).collect(),
            ),
        };
        // Messages echo submitted text, so each stored one is cut.
        let errors: Vec<String> = errors
            .iter()
            .take(MAX_DETAIL_ERRORS)
            .map(|error| error.chars().take(MAX_MESSAGE_CHARS).collect())
            .collect();
        let summary = errors.first().map_or(kind, String::as_str).to_owned();
        let finding = new_id();
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,attempt_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,'blocking',$6,$7,$8)")
            .bind(finding)
            .bind(project.as_uuid())
            .bind(run.as_uuid())
            .bind(attempt.map(|id| id.as_uuid()))
            .bind(kind)
            .bind(summary)
            .bind(json!({"errors": errors}))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let event = NewHistory {
            project_id: project,
            run_id: run,
            step_id: None,
            attempt_id: attempt,
            event_name,
            from_status: None,
            to_status: None,
            cause: None,
            actor: actor.clone(),
            payload: json!({"schema_version": 1, "finding_id": finding}),
            occurred_at: now,
        };
        history::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(())
    }
}
