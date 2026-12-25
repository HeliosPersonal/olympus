//! The Developer and QA pair, taken from the stored verdict.

use olympus_app::release::{EvidenceError, EvidenceOutcome, PairEvidence, ProducerIdentity};
use olympus_domain::{
    domain::actor::Actor,
    ids::{CandidateId, ProjectId, RunId},
    release::{EvidenceKind, EvidenceStatus},
};
use serde_json::json;
use sqlx::{PgConnection, Row};

use super::{
    PgReleaseEvidence,
    evidence::{Candidate, NewRow, append, audit_rejection},
    lock_run, lock_target, storage,
};

/// The Developer and QA commits of a passed verdict whose tree is the merged tree.
async fn verified_commits(
    conn: &mut PgConnection,
    pair: &PairEvidence,
) -> Result<(String, String), EvidenceError> {
    let row = sqlx::query("SELECT developer_sha, qa_sha, composed_tree_sha FROM olympus.verification_verdict WHERE id = $1 AND project_id = $2 AND run_id = $3 AND outcome = 'pass'")
        .bind(pair.verdict_id)
        .bind(pair.project.as_uuid())
        .bind(pair.run.as_uuid())
        .fetch_optional(conn)
        .await
        .map_err(storage)?
        .ok_or(EvidenceError::VerdictNotPassed)?;
    let tree: String = row.try_get("composed_tree_sha").map_err(storage)?;
    if tree != pair.merged_tree_sha {
        return Err(EvidenceError::TreeMismatch);
    }
    Ok((
        row.try_get("developer_sha").map_err(storage)?,
        row.try_get("qa_sha").map_err(storage)?,
    ))
}

/// The newest live candidate of the run for the merged commit, with its target locked, and the
/// name of that target.
async fn merged_candidate(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
    merged_sha: &str,
) -> Result<(Candidate, String), EvidenceError> {
    let targets: Vec<String> = sqlx::query_scalar("SELECT DISTINCT t.target_id FROM olympus.release_candidate c JOIN olympus.release_target t ON t.id = c.target_id WHERE c.project_id = $1 AND c.run_id = $2 ORDER BY t.target_id")
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .fetch_all(&mut *conn)
        .await
        .map_err(storage)?;
    if targets.is_empty() {
        return Err(EvidenceError::CandidateNotFound);
    }
    for target in &targets {
        lock_target(conn, project, target).await?;
    }
    let row = sqlx::query("SELECT c.id, c.image_digest, c.state::text AS state, c.target_revision, t.base_digest, t.target_id FROM olympus.release_candidate c JOIN olympus.release_target t ON t.id = c.target_id WHERE c.project_id = $1 AND c.run_id = $2 AND c.source_sha = $3 AND c.state <> 'superseded' ORDER BY c.created_at DESC, c.id DESC LIMIT 1")
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(merged_sha)
        .fetch_optional(conn)
        .await
        .map_err(storage)?
        .ok_or(EvidenceError::SourceMismatch)?;
    let candidate = Candidate {
        id: CandidateId(row.try_get("id").map_err(storage)?),
        project,
        run,
        source_sha: merged_sha.to_owned(),
        image_digest: row.try_get("image_digest").map_err(storage)?,
        state: row.try_get("state").map_err(storage)?,
        target_revision: row.try_get("target_revision").map_err(storage)?,
        base_digest: row.try_get("base_digest").map_err(storage)?,
    };
    Ok((candidate, row.try_get("target_id").map_err(storage)?))
}

impl PgReleaseEvidence {
    pub(super) async fn record_pair(
        &self,
        actor: &Actor,
        pair: PairEvidence,
    ) -> Result<EvidenceOutcome, EvidenceError> {
        if !matches!(actor, Actor::Orchestrator(_) | Actor::Owner(_)) {
            return Err(EvidenceError::Forbidden);
        }
        let mut tx = self.pool.begin().await.map_err(storage)?;
        lock_run(&mut tx, pair.project, pair.run).await?;
        let (developer_sha, qa_sha) = verified_commits(&mut tx, &pair).await?;
        let (candidate, target) =
            merged_candidate(&mut tx, pair.project, pair.run, &pair.merged_sha).await?;
        // Read after the target locks, as for producer evidence.
        let now = self.clock.now();
        let build_run: String = sqlx::query_scalar("SELECT producer_run_id FROM olympus.release_evidence WHERE candidate_id = $1 AND kind = 'build' ORDER BY seq DESC LIMIT 1")
            .bind(candidate.id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .ok_or(EvidenceError::CandidateNotFound)?;
        let producer = ProducerIdentity {
            repository: "olympus".into(),
            workflow: "olympus-orchestrator".into(),
            git_ref: "internal".into(),
            run_id: build_run,
            run_attempt: 0,
        };
        let result = json!({"implementation_commit_sha":developer_sha,"qa_commit_sha":qa_sha,
            "verdict_id":pair.verdict_id});
        let row = NewRow {
            kind: EvidenceKind::Pair,
            producer: &producer,
            status: EvidenceStatus::Passed,
            result: &result,
            observed_at: now,
        };
        match append(&mut tx, &candidate, row, actor, now).await {
            Err(EvidenceError::Conflict) => {
                let kind = EvidenceKind::Pair;
                audit_rejection(
                    &mut tx,
                    pair.project,
                    actor,
                    "evidence_conflict",
                    &target,
                    kind,
                    now,
                )
                .await?;
                tx.commit().await.map_err(storage)?;
                Err(EvidenceError::Conflict)
            }
            outcome => {
                if matches!(outcome, Ok(EvidenceOutcome::Recorded { .. })) {
                    tx.commit().await.map_err(storage)?;
                }
                outcome
            }
        }
    }
}
