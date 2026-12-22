//! SQL of the immutable analyst brief revisions.

use olympus_app::workflow::ledger::{AnalystBriefRow, LedgerError, NewBrief};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ArtifactId, ProjectId, RunId},
};
use serde_json::json;
use sqlx::{PgConnection, Row, postgres::PgRow};

use super::context_pack::{PgBriefLedger, adapter, artifact_sha256, digest, lock_run};
use crate::{
    ids::new_id,
    storage::history::{self, NewHistory},
};

fn brief_row(row: &PgRow) -> Result<AnalystBriefRow, sqlx::Error> {
    Ok(AnalystBriefRow {
        id: row.try_get("id")?,
        project_id: ProjectId::from_uuid(row.try_get("project_id")?),
        run_id: RunId::from_uuid(row.try_get("run_id")?),
        revision: row.try_get("revision")?,
        supersedes_id: row.try_get("supersedes_id")?,
        context_pack_id: row.try_get("context_pack_id")?,
        artifact_id: ArtifactId::from_uuid(row.try_get("artifact_id")?),
        content_sha256: digest(row, "content_sha256")?,
    })
}

/// The highest revision of the run's brief.
pub(crate) async fn current(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<Option<AnalystBriefRow>, sqlx::Error> {
    sqlx::query("SELECT * FROM olympus.analyst_brief WHERE run_id=$1 AND project_id=$2 ORDER BY revision DESC LIMIT 1")
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(conn)
        .await?
        .map(|row| brief_row(&row))
        .transpose()
}

/// Inserts the next revision; the run lock lets one of two concurrent submitters win.
pub(crate) async fn accept(
    ledger: &PgBriefLedger,
    actor: &Actor,
    new: NewBrief,
) -> Result<AnalystBriefRow, LedgerError> {
    let mut tx = ledger.pool.begin().await.map_err(adapter)?;
    lock_run(&mut tx, new.project_id, new.run_id)
        .await
        .map_err(adapter)?;
    let previous = current(&mut tx, new.project_id, new.run_id)
        .await
        .map_err(adapter)?;
    let highest = previous.as_ref().map_or(0, |brief| brief.revision);
    if new.revision != highest + 1 {
        return Err(LedgerError::RevisionTaken { current: highest });
    }
    let row = AnalystBriefRow {
        id: new_id(),
        project_id: new.project_id,
        run_id: new.run_id,
        revision: new.revision,
        supersedes_id: previous.map(|brief| brief.id),
        context_pack_id: new.doc.context_pack_id,
        artifact_id: new.artifact_id,
        content_sha256: artifact_sha256(&mut tx, new.project_id, new.artifact_id)
            .await
            .map_err(adapter)?,
    };
    let criteria = i32::try_from(new.doc.criteria.len()).map_err(adapter)?;
    let cases = i32::try_from(new.doc.cases.len()).map_err(adapter)?;
    let now = ledger.clock.now();
    sqlx::query("INSERT INTO olympus.analyst_brief (id,project_id,run_id,task_id,task_revision,revision,supersedes_id,context_pack_id,artifact_id,content_sha256,criteria_count,case_count,analyst_attempt_id,reason,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)")
        .bind(row.id)
        .bind(row.project_id.as_uuid())
        .bind(row.run_id.as_uuid())
        .bind(new.doc.task_id)
        .bind(new.doc.task_revision)
        .bind(row.revision)
        .bind(row.supersedes_id)
        .bind(row.context_pack_id)
        .bind(row.artifact_id.as_uuid())
        .bind(row.content_sha256.as_slice())
        .bind(criteria)
        .bind(cases)
        .bind(new.analyst_attempt_id.map(|id| id.as_uuid()))
        .bind(&new.reason)
        .bind(actor.as_history_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(adapter)?;
    let event = NewHistory {
        project_id: row.project_id,
        run_id: row.run_id,
        step_id: None,
        attempt_id: new.analyst_attempt_id,
        event_name: if row.revision == 1 {
            "workflow.brief.accepted"
        } else {
            "workflow.brief.revised"
        },
        from_status: None,
        to_status: None,
        cause: None,
        actor: actor.clone(),
        payload: json!({
            "schema_version": 1,
            "brief_id": row.id,
            "revision": row.revision,
            "supersedes_id": row.supersedes_id,
            "reason": new.reason,
        }),
        occurred_at: now,
    };
    history::append(&mut tx, &event).await.map_err(adapter)?;
    tx.commit().await.map_err(adapter)?;
    Ok(row)
}
