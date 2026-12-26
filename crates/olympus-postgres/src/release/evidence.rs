//! Writing one evidence row and judging its candidate.

use chrono::{DateTime, Duration, Utc};
use olympus_app::release::{EvidenceError, EvidenceOutcome, NewEvidence, ProducerIdentity};
use olympus_domain::{
    domain::actor::Actor,
    ids::{CandidateId, ProjectId, RunId},
    release::{
        CandidateFacts, EVIDENCE_FUTURE_SKEW_SECS, EvidenceKind, EvidenceStatus, RELEASE_REF,
        ResultError, evaluate, is_commit_sha, is_image_digest, result_status,
        verification_revision,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use super::{PgReleaseEvidence, lock_run, lock_target, projection, storage};
use crate::{
    ids::new_id,
    storage::{
        audit::{self, NewAudit},
        history::{self, NewHistory},
    },
};

/// A candidate as a writer holds it.
pub(super) struct Candidate {
    pub(super) id: CandidateId,
    pub(super) project: ProjectId,
    pub(super) run: RunId,
    pub(super) source_sha: String,
    pub(super) image_digest: String,
    pub(super) state: String,
    pub(super) target_revision: Option<String>,
    pub(super) base_digest: Option<String>,
}

/// The row to add to a candidate.
pub(super) struct NewRow<'a> {
    pub(super) kind: EvidenceKind,
    pub(super) producer: &'a ProducerIdentity,
    pub(super) status: EvidenceStatus,
    pub(super) result: &'a Value,
    pub(super) observed_at: DateTime<Utc>,
}

async fn event(
    conn: &mut PgConnection,
    candidate: (ProjectId, RunId, CandidateId),
    event_name: &'static str,
    kind: Option<EvidenceKind>,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<(), EvidenceError> {
    let (project_id, run_id, id) = candidate;
    let mut payload = json!({"schema_version":1,"candidate_id":id});
    if let Some(kind) = kind {
        payload["kind"] = json!(kind);
    }
    history::append(
        conn,
        &NewHistory {
            project_id,
            run_id,
            step_id: None,
            attempt_id: None,
            event_name,
            from_status: None,
            to_status: None,
            cause: None,
            actor: actor.clone(),
            payload,
            occurred_at: now,
        },
    )
    .await
    .map_err(storage)?;
    Ok(())
}

/// Audits why evidence was refused. The caller commits it and then returns the error.
pub(super) async fn audit_rejection(
    conn: &mut PgConnection,
    project: ProjectId,
    actor: &Actor,
    reason: &str,
    target: &str,
    kind: EvidenceKind,
    now: DateTime<Utc>,
) -> Result<(), EvidenceError> {
    audit::append(
        conn,
        &NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name: "release.evidence.rejected",
            payload: json!({"schema_version":1,"reason":reason,"target":target,"kind":kind}),
            occurred_at: now,
        },
    )
    .await
    .map_err(storage)?;
    Ok(())
}

/// Adds the row, judges all rows and moves the candidate unless it is superseded.
pub(super) async fn append(
    conn: &mut PgConnection,
    candidate: &Candidate,
    row: NewRow<'_>,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<EvidenceOutcome, EvidenceError> {
    let candidate_id = candidate.id;
    let inserted = sqlx::query("INSERT INTO olympus.release_evidence (id, project_id, candidate_id, kind, source_sha, image_digest, producer_repository, producer_workflow, producer_ref, producer_run_id, producer_run_attempt, status, result, observed_at, recorded_at) VALUES ($1,$2,$3,$4::olympus.evidence_kind,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15) ON CONFLICT (candidate_id, kind, producer_run_id, producer_run_attempt) DO NOTHING")
        .bind(new_id())
        .bind(candidate.project.as_uuid())
        .bind(candidate_id.as_uuid())
        .bind(row.kind.as_str())
        .bind(&candidate.source_sha)
        .bind(&candidate.image_digest)
        .bind(&row.producer.repository)
        .bind(&row.producer.workflow)
        .bind(&row.producer.git_ref)
        .bind(&row.producer.run_id)
        .bind(row.producer.run_attempt)
        .bind(row.status.as_str())
        .bind(row.result)
        .bind(row.observed_at)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(storage)?
        .rows_affected()
        == 1;
    if !inserted {
        let stored: Value = sqlx::query_scalar("SELECT result FROM olympus.release_evidence WHERE candidate_id = $1 AND kind = $2::olympus.evidence_kind AND producer_run_id = $3 AND producer_run_attempt = $4")
            .bind(candidate_id.as_uuid())
            .bind(row.kind.as_str())
            .bind(&row.producer.run_id)
            .bind(row.producer.run_attempt)
            .fetch_one(conn)
            .await
            .map_err(storage)?;
        return if &stored == row.result {
            Ok(EvidenceOutcome::Duplicate { candidate_id })
        } else {
            Err(EvidenceError::Conflict)
        };
    }
    let scope = (candidate.project, candidate.run, candidate_id);
    event(
        conn,
        scope,
        "release.evidence.recorded",
        Some(row.kind),
        actor,
        now,
    )
    .await?;
    let rows = projection::rows(conn, &[candidate_id.as_uuid()]).await?;
    let rows: Vec<_> = rows.into_iter().map(|(_, row)| row).collect();
    let superseded = candidate.state == "superseded";
    let facts = CandidateFacts {
        superseded,
        target_revision: candidate.target_revision.clone(),
        base_digest: candidate.base_digest.clone(),
    };
    let qualified = evaluate(&facts, &rows, now).qualified;
    if !superseded {
        let (state, revision) = if qualified {
            ("complete", verification_revision(&rows))
        } else {
            ("collecting", None)
        };
        sqlx::query("UPDATE olympus.release_candidate SET state = $2::olympus.candidate_state, verification_revision = $3, updated_at = $4 WHERE id = $1")
            .bind(candidate_id.as_uuid())
            .bind(state)
            .bind(revision)
            .bind(now)
            .execute(&mut *conn)
            .await
            .map_err(storage)?;
        if qualified && candidate.state != "complete" {
            event(conn, scope, "release.candidate.completed", None, actor, now).await?;
        }
    }
    Ok(EvidenceOutcome::Recorded {
        candidate_id,
        qualified,
    })
}

/// The target of a producer's evidence.
struct Target {
    id: Uuid,
    image_repo: String,
    source_repository: String,
    source_workflow: String,
    base_digest: Option<String>,
}

async fn target(
    conn: &mut PgConnection,
    project: ProjectId,
    target: &str,
) -> Result<Target, EvidenceError> {
    let row = sqlx::query("SELECT id, image_repo, source_repository, source_workflow, base_digest FROM olympus.release_target WHERE project_id = $1 AND target_id = $2")
        .bind(project.as_uuid())
        .bind(target)
        .fetch_optional(conn)
        .await
        .map_err(storage)?
        .ok_or(EvidenceError::UnknownTarget)?;
    Ok(Target {
        id: row.try_get("id").map_err(storage)?,
        image_repo: row.try_get("image_repo").map_err(storage)?,
        source_repository: row.try_get("source_repository").map_err(storage)?,
        source_workflow: row.try_get("source_workflow").map_err(storage)?,
        base_digest: row.try_get("base_digest").map_err(storage)?,
    })
}

/// The candidate of the image. A build without one creates it and supersedes the others.
async fn candidate(
    conn: &mut PgConnection,
    evidence: &NewEvidence,
    target: &Target,
    actor: &Actor,
    now: DateTime<Utc>,
) -> Result<Candidate, EvidenceError> {
    let project = evidence.project;
    let found = sqlx::query("SELECT id, run_id, source_sha, state::text AS state, target_revision FROM olympus.release_candidate WHERE project_id = $1 AND target_id = $2 AND image_digest = $3 FOR UPDATE")
        .bind(project.as_uuid())
        .bind(target.id)
        .bind(&evidence.image_digest)
        .fetch_optional(&mut *conn)
        .await
        .map_err(storage)?;
    if let Some(row) = found {
        return Ok(Candidate {
            id: CandidateId(row.try_get("id").map_err(storage)?),
            project,
            run: RunId(row.try_get("run_id").map_err(storage)?),
            source_sha: row.try_get("source_sha").map_err(storage)?,
            image_digest: evidence.image_digest.clone(),
            state: row.try_get("state").map_err(storage)?,
            target_revision: row.try_get("target_revision").map_err(storage)?,
            base_digest: target.base_digest.clone(),
        });
    }
    if evidence.kind != EvidenceKind::Build {
        return Err(EvidenceError::CandidateNotFound);
    }
    let older: Vec<(Uuid, Uuid)> = sqlx::query_as("UPDATE olympus.release_candidate SET state = 'superseded', verification_revision = NULL, updated_at = $3 WHERE project_id = $1 AND target_id = $2 AND state <> 'superseded' RETURNING id, run_id")
        .bind(project.as_uuid())
        .bind(target.id)
        .bind(now)
        .fetch_all(&mut *conn)
        .await
        .map_err(storage)?;
    for (id, run) in older {
        let scope = (project, RunId(run), CandidateId(id));
        event(
            conn,
            scope,
            "release.candidate.superseded",
            None,
            actor,
            now,
        )
        .await?;
    }
    let id = CandidateId(new_id());
    sqlx::query("INSERT INTO olympus.release_candidate (id, project_id, run_id, target_id, source_sha, image_digest, target_revision, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$8)")
        .bind(id.as_uuid())
        .bind(project.as_uuid())
        .bind(evidence.run.as_uuid())
        .bind(target.id)
        .bind(&evidence.source_sha)
        .bind(&evidence.image_digest)
        .bind(&target.base_digest)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(storage)?;
    let scope = (project, evidence.run, id);
    event(conn, scope, "release.candidate.created", None, actor, now).await?;
    Ok(Candidate {
        id,
        project,
        run: evidence.run,
        source_sha: evidence.source_sha.clone(),
        image_digest: evidence.image_digest.clone(),
        state: "collecting".into(),
        target_revision: target.base_digest.clone(),
        base_digest: target.base_digest.clone(),
    })
}

impl PgReleaseEvidence {
    pub(super) async fn record(
        &self,
        evidence: NewEvidence,
    ) -> Result<EvidenceOutcome, EvidenceError> {
        let project = evidence.project;
        let producer = &evidence.producer;
        let actor = Actor::Machine(format!("github-oidc:{}", producer.repository));
        let mut tx = self.pool.begin().await.map_err(storage)?;
        lock_run(&mut tx, project, evidence.run).await?;
        lock_target(&mut tx, project, &evidence.target).await?;
        // Read after the lock, so that a writer that waited does not judge with an old instant.
        let now = self.clock.now();
        let target = target(&mut tx, project, &evidence.target).await?;
        let refused = |reason| (reason, evidence.target.as_str(), evidence.kind);
        let status = if producer.repository != target.source_repository
            || producer.workflow != target.source_workflow
            || producer.git_ref != RELEASE_REF
        {
            Err((
                refused("producer_not_trusted"),
                EvidenceError::ProducerNotTrusted,
            ))
        } else if evidence.kind == EvidenceKind::Pair {
            return Err(EvidenceError::Forbidden);
        } else {
            match result_status(
                evidence.kind,
                &evidence.result,
                &target.image_repo,
                &evidence.image_digest,
            ) {
                Ok(status) => Ok(status),
                Err(ResultError::Simulated) => {
                    Err((refused("simulated_evidence"), EvidenceError::Simulated))
                }
                Err(ResultError::Invalid) => return Err(EvidenceError::InvalidResult),
            }
        };
        let status = match status {
            Ok(status) => status,
            Err(((reason, name, kind), error)) => {
                audit_rejection(&mut tx, project, &actor, reason, name, kind, now).await?;
                tx.commit().await.map_err(storage)?;
                return Err(error);
            }
        };
        if evidence.observed_at > now + Duration::seconds(EVIDENCE_FUTURE_SKEW_SECS)
            || !is_commit_sha(&evidence.source_sha)
            || !is_image_digest(&evidence.image_digest)
        {
            return Err(EvidenceError::InvalidResult);
        }
        let candidate = candidate(&mut tx, &evidence, &target, &actor, now).await?;
        if candidate.source_sha != evidence.source_sha {
            return Err(EvidenceError::SourceMismatch);
        }
        let outcome = if candidate.run != evidence.run {
            Err(EvidenceError::Conflict)
        } else {
            let row = NewRow {
                kind: evidence.kind,
                producer,
                status,
                result: &evidence.result,
                observed_at: evidence.observed_at,
            };
            append(&mut tx, &candidate, row, &actor, now).await
        };
        match outcome {
            Ok(recorded @ EvidenceOutcome::Recorded { .. }) => {
                tx.commit().await.map_err(storage)?;
                Ok(recorded)
            }
            Err(EvidenceError::Conflict) => {
                // Nothing was written before a conflict, so only the audit row is committed.
                let (name, kind) = (&evidence.target, evidence.kind);
                audit_rejection(
                    &mut tx,
                    project,
                    &actor,
                    "evidence_conflict",
                    name,
                    kind,
                    now,
                )
                .await?;
                tx.commit().await.map_err(storage)?;
                Err(EvidenceError::Conflict)
            }
            other => other,
        }
    }
}
