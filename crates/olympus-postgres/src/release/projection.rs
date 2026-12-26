//! Reading evidence rows and the redacted view of candidates.

use chrono::{DateTime, Utc};
use olympus_app::release::{CandidateView, EvidenceError, EvidenceView, SmokeView, TestsView};
use olympus_domain::{
    ids::{CandidateId, ProjectId, RunId},
    release::{CandidateFacts, EvidenceKind, EvidenceRow, evaluate},
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::{PgReleaseEvidence, storage};

/// A stored enum label or JSON value as its Rust type.
fn decode<T: DeserializeOwned>(value: Value) -> Result<T, EvidenceError> {
    serde_json::from_value(value).map_err(storage)
}

/// The rows of the candidates with their candidate, in `seq` order.
pub(super) async fn rows(
    conn: &mut PgConnection,
    candidates: &[Uuid],
) -> Result<Vec<(Uuid, EvidenceRow)>, EvidenceError> {
    let rows = sqlx::query("SELECT candidate_id, kind::text AS kind, status, producer_run_id, producer_run_attempt, observed_at, result FROM olympus.release_evidence WHERE candidate_id = ANY($1) ORDER BY seq")
        .bind(candidates)
        .fetch_all(conn)
        .await
        .map_err(storage)?;
    rows.iter()
        .map(|row| {
            let kind: String = row.try_get("kind").map_err(storage)?;
            let status: String = row.try_get("status").map_err(storage)?;
            let evidence = EvidenceRow {
                kind: decode(kind.into())?,
                status: decode(status.into())?,
                producer_run_id: row.try_get("producer_run_id").map_err(storage)?,
                producer_run_attempt: row.try_get("producer_run_attempt").map_err(storage)?,
                observed_at: row.try_get("observed_at").map_err(storage)?,
                result: row.try_get("result").map_err(storage)?,
            };
            Ok((row.try_get("candidate_id").map_err(storage)?, evidence))
        })
        .collect()
}

fn smoke(row: &EvidenceRow) -> Option<SmokeView> {
    let text = |key: &str| row.result.get(key)?.as_str().map(str::to_owned);
    Some(SmokeView {
        image_digest: text("image_digest_run")?,
        result: text("status")?,
        fixture_id: text("fixture_id")?,
        health_status: row.result.get("health_status")?.as_u64()?,
        cleanup: text("cleanup")?,
        started_at: text("started_at")?,
        finished_at: text("finished_at")?,
    })
}

fn tests(row: &EvidenceRow) -> Option<TestsView> {
    let count = |key: &str| row.result.get(key)?.as_u64();
    Some(TestsView {
        passed: count("passed")?,
        failed: count("failed")?,
        skipped: count("skipped")?,
        status: row.status,
    })
}

/// The view of one candidate row, judged at `now`.
fn view(
    candidate: &PgRow,
    rows: &[EvidenceRow],
    now: DateTime<Utc>,
) -> Result<CandidateView, EvidenceError> {
    let state: String = candidate.try_get("state").map_err(storage)?;
    let target_revision: Option<String> = candidate.try_get("target_revision").map_err(storage)?;
    let facts = CandidateFacts {
        superseded: state == "superseded",
        target_revision: target_revision.clone(),
        base_digest: candidate.try_get("base_digest").map_err(storage)?,
    };
    let newest = |kind: EvidenceKind| rows.iter().rev().find(|row| row.kind == kind);
    let commit = |key: &str| {
        newest(EvidenceKind::Pair)
            .and_then(|row| row.result.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let verdict = evaluate(&facts, rows, now);
    // A candidate that does not qualify at read time reads as collecting, without a revision.
    let (state, verification_revision) = if facts.superseded || verdict.qualified {
        let revision = candidate
            .try_get("verification_revision")
            .map_err(storage)?;
        (state, revision)
    } else {
        ("collecting".to_owned(), None)
    };
    Ok(CandidateView {
        id: CandidateId(candidate.try_get("id").map_err(storage)?),
        run_id: RunId(candidate.try_get("run_id").map_err(storage)?),
        target: candidate.try_get("target").map_err(storage)?,
        source_sha: candidate.try_get("source_sha").map_err(storage)?,
        image_digest: candidate.try_get("image_digest").map_err(storage)?,
        target_revision,
        state,
        verification_revision,
        verdict,
        implementation_commit_sha: commit("implementation_commit_sha"),
        qa_commit_sha: commit("qa_commit_sha"),
        smoke: newest(EvidenceKind::Smoke).and_then(smoke),
        tests: newest(EvidenceKind::Tests).and_then(tests),
        evidence: rows
            .iter()
            .map(|row| EvidenceView {
                kind: row.kind,
                status: row.status,
                producer_run_id: row.producer_run_id.clone(),
                producer_run_attempt: row.producer_run_attempt,
                observed_at: row.observed_at,
            })
            .collect(),
        created_at: candidate.try_get("created_at").map_err(storage)?,
    })
}

impl PgReleaseEvidence {
    /// The candidates of the project, newest first, read from one snapshot.
    pub(super) async fn views(
        &self,
        project: ProjectId,
        run: Option<RunId>,
        target: Option<&str>,
        limit: u32,
    ) -> Result<Vec<CandidateView>, EvidenceError> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        let found = read(&mut tx, project, run, target, limit).await?;
        tx.commit().await.map_err(storage)?;
        judge(&found, self.clock.now())
    }
}

/// The stored candidates, newest first, and the evidence rows of all of them.
pub(super) struct Stored {
    candidates: Vec<PgRow>,
    ids: Vec<Uuid>,
    evidence: Vec<(Uuid, EvidenceRow)>,
}

pub(super) async fn read(
    conn: &mut PgConnection,
    project: ProjectId,
    run: Option<RunId>,
    target: Option<&str>,
    limit: u32,
) -> Result<Stored, EvidenceError> {
    let candidates = sqlx::query("SELECT c.id, c.run_id, t.target_id AS target, c.source_sha, c.image_digest, c.target_revision, c.state::text AS state, c.verification_revision, c.created_at, t.base_digest FROM olympus.release_candidate c JOIN olympus.release_target t ON t.id = c.target_id WHERE c.project_id = $1 AND ($2::uuid IS NULL OR c.run_id = $2) AND ($3::text IS NULL OR t.target_id = $3) ORDER BY c.created_at DESC, c.id DESC LIMIT $4")
        .bind(project.as_uuid())
        .bind(run.map(|run| run.as_uuid()))
        .bind(target)
        .bind(i64::from(limit))
        .fetch_all(&mut *conn)
        .await
        .map_err(storage)?;
    let ids = candidates
        .iter()
        .map(|row| row.try_get("id").map_err(storage))
        .collect::<Result<Vec<Uuid>, _>>()?;
    let evidence = rows(conn, &ids).await?;
    Ok(Stored {
        candidates,
        ids,
        evidence,
    })
}

/// The views of the stored candidates, judged at `now`.
pub(super) fn judge(
    stored: &Stored,
    now: DateTime<Utc>,
) -> Result<Vec<CandidateView>, EvidenceError> {
    stored
        .candidates
        .iter()
        .zip(&stored.ids)
        .map(|(candidate, id)| {
            let own: Vec<EvidenceRow> = stored
                .evidence
                .iter()
                .filter(|(candidate_id, _)| candidate_id == id)
                .map(|(_, row)| row.clone())
                .collect();
            view(candidate, &own, now)
        })
        .collect()
}
