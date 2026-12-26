//! The single-use claim of an approval and the report of its rollout.

use chrono::{DateTime, SecondsFormat, Utc};
use olympus_app::release::approval::{
    ClaimRequest, Claimed, DeployCaller, GuardError, ReportOutcome, ReportRequest,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, StepId},
    release::{
        RELEASE_REF,
        approval::{ClaimDecision, ClaimDenial, ClaimFacts, ClaimInput, check_claim},
    },
    workflow::operations::OperationState,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::{
    approval::{PgReleaseApproval, operation_state, read_error},
    lock_run, lock_target,
    observe::start_observation,
};
use crate::{
    ids::new_id,
    storage::{
        audit::{self, NewAudit},
        history::{self, NewHistory},
    },
};

/// The release approval with its target, operation and events.
const APPROVAL: &str = "SELECT ra.approval_id, ra.run_id, ra.action, ra.target, ra.image_digest, ra.source_sha, ra.target_revision, ra.operation_key, ra.expires_at, ra.candidate_id, ra.project_id, t.id AS target_row, \
    t.namespace, t.deployment, t.image_repo, t.deploy_repository, t.deploy_workflow, o.id AS operation_id, o.step_id, o.state::text AS operation_state, o.result, r.status::text AS run_status, s.status::text AS deploy_status, \
    (ra.candidate_id IS NULL OR (c.state <> 'superseded' AND c.verification_revision IS NOT DISTINCT FROM ra.verification_revision)) AS candidate_current, \
    EXISTS(SELECT 1 FROM olympus.release_approval_event e WHERE e.approval_id = ra.approval_id AND e.kind = 'revoked') AS revoked, \
    consumed.workflow_run_id, consumed.workflow_run_attempt \
    FROM olympus.release_approval ra \
    JOIN olympus.release_target t ON t.project_id = ra.project_id AND t.target_id = ra.target \
    LEFT JOIN olympus.release_candidate c ON c.id = ra.candidate_id \
    JOIN olympus.run r ON r.id = ra.run_id \
    JOIN olympus.operation o ON o.project_id = ra.project_id AND o.operation_key = ra.operation_key \
    JOIN olympus.step s ON s.id = o.step_id \
    LEFT JOIN olympus.release_approval_event consumed ON consumed.approval_id = ra.approval_id AND consumed.kind = 'consumed' \
    WHERE ra.project_id = $1";

fn get<'r, T>(row: &'r PgRow, column: &str) -> Result<T, GuardError>
where
    T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    Ok(row.try_get(column).map_err(read_error)?)
}

/// Reads the approval, locks its run and target, and reads it again under the locks.
async fn locked(
    conn: &mut PgConnection,
    project: ProjectId,
    filter: &str,
    approval: Option<Uuid>,
    operation_key: Option<&str>,
) -> Result<Option<PgRow>, GuardError> {
    let sql = format!("{APPROVAL} AND {filter}");
    let query = || {
        let query = sqlx::query(&sql).bind(project.as_uuid());
        match (approval, operation_key) {
            (Some(id), _) => query.bind(id),
            (None, key) => query.bind(key.map(str::to_owned)),
        }
    };
    let Some(row) = query()
        .fetch_optional(&mut *conn)
        .await
        .map_err(read_error)?
    else {
        return Ok(None);
    };
    lock_run(conn, project, RunId(get(&row, "run_id")?))
        .await
        .map_err(read_error)?;
    let target: String = get(&row, "target")?;
    lock_target(conn, project, &target)
        .await
        .map_err(read_error)?;
    Ok(query().fetch_optional(conn).await.map_err(read_error)?)
}

fn check_pin(row: &PgRow, caller: &DeployCaller) -> Result<(), GuardError> {
    let repository: String = get(row, "deploy_repository")?;
    let workflow: String = get(row, "deploy_workflow")?;
    let pinned = caller.repository == repository
        && caller.git_ref == RELEASE_REF
        && caller.workflow == format!("{repository}/{workflow}@{RELEASE_REF}")
        && caller.environment.is_none();
    if pinned {
        Ok(())
    } else {
        Err(GuardError::Forbidden)
    }
}

fn actor(caller: &DeployCaller) -> Actor {
    Actor::Machine(format!("github-oidc:{}", caller.repository))
}

async fn event(
    conn: &mut PgConnection,
    caller: &DeployCaller,
    row: &PgRow,
    event_name: &'static str,
    now: DateTime<Utc>,
) -> Result<(), GuardError> {
    history::append(
        conn,
        &NewHistory {
            project_id: caller.project,
            run_id: RunId(get(row, "run_id")?),
            step_id: Some(StepId::from_uuid(get(row, "step_id")?)),
            attempt_id: None,
            event_name,
            from_status: None,
            to_status: None,
            cause: None,
            actor: actor(caller),
            payload: json!({"schema_version":1,"approval_id":get::<Uuid>(row, "approval_id")?}),
            occurred_at: now,
        },
    )
    .await
    .map_err(read_error)?;
    Ok(())
}

impl PgReleaseApproval {
    /// Claims the approval, or says why not. Writes nothing when it refuses.
    async fn try_claim(
        &self,
        conn: &mut PgConnection,
        caller: &DeployCaller,
        request: &ClaimRequest,
    ) -> Result<Claimed, GuardError> {
        let row = locked(
            conn,
            caller.project,
            "ra.approval_id = $2",
            Some(request.approval_id),
            None,
        )
        .await?
        .ok_or(GuardError::Denied(ClaimDenial::ApprovalNotFound))?;
        check_pin(&row, caller)?;
        let target: String = get(&row, "target")?;
        let image_digest: String = get(&row, "image_digest")?;
        let source_sha: String = get(&row, "source_sha")?;
        let target_revision: Option<String> = get(&row, "target_revision")?;
        let consumer: Option<String> = get(&row, "workflow_run_id")?;
        let attempt: Option<i32> = get(&row, "workflow_run_attempt")?;
        let run_status: String = get(&row, "run_status")?;
        let deploy_status: String = get(&row, "deploy_status")?;
        let facts = ClaimFacts {
            target: &target,
            image_digest: &image_digest,
            source_sha: &source_sha,
            revoked: get(&row, "revoked")?,
            // A run that is being cancelled or has failed no longer wants the deploy either.
            run_cancelled: matches!(run_status.as_str(), "cancelling" | "cancelled" | "failed")
                || deploy_status == "failed",
            consumed_by: consumer.as_deref().zip(attempt),
            operation: operation_state(get(&row, "operation_state")?)?,
            expires_at: get(&row, "expires_at")?,
            candidate_current: get(&row, "candidate_current")?,
            target_revision: target_revision.as_deref(),
        };
        let input = ClaimInput {
            target: &request.target,
            image_digest: &request.image_digest,
            source_sha: &request.source_sha,
            live_digest: request.live_digest.as_deref(),
            run_id: &request.workflow_run_id,
            run_attempt: request.workflow_run_attempt,
        };
        let now = self.clock.now();
        let decision = check_claim(&facts, &input, now).map_err(GuardError::Denied)?;
        if decision == ClaimDecision::Claim {
            sqlx::query("INSERT INTO olympus.release_approval_event (id, project_id, approval_id, kind, workflow_run_id, workflow_run_attempt, actor, recorded_at) VALUES ($1,$2,$3,'consumed',$4,$5,$6,$7)")
                .bind(new_id())
                .bind(caller.project.as_uuid())
                .bind(request.approval_id)
                .bind(&request.workflow_run_id)
                .bind(request.workflow_run_attempt)
                .bind(actor(caller).as_history_string())
                .bind(now)
                .execute(&mut *conn)
                .await
                .map_err(read_error)?;
            sqlx::query("UPDATE olympus.operation SET state = 'dispatched', updated_at = $2 WHERE id = $1 AND state IN ('reserved', 'uncertain')")
                .bind(get::<Uuid>(&row, "operation_id")?)
                .bind(now)
                .execute(&mut *conn)
                .await
                .map_err(read_error)?;
            event(conn, caller, &row, "release.approval.consumed", now).await?;
        }
        Ok(Claimed {
            already: decision == ClaimDecision::AlreadyClaimed,
            operation_key: get(&row, "operation_key")?,
            action: get(&row, "action")?,
            namespace: get(&row, "namespace")?,
            deployment: get(&row, "deployment")?,
            image: get(&row, "image_repo")?,
            target,
            image_digest,
            source_sha,
            target_revision,
        })
    }

    pub(super) async fn claim_approval(
        &self,
        caller: &DeployCaller,
        request: ClaimRequest,
    ) -> Result<Claimed, GuardError> {
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        let outcome = self.try_claim(&mut tx, caller, &request).await;
        let reason = match &outcome {
            Ok(_) => None,
            Err(GuardError::Denied(denial)) => Some(denial.code()),
            Err(GuardError::Forbidden) => Some("forbidden"),
            Err(_) => return outcome,
        };
        if let Some(reason) = reason {
            audit::append(
                &mut tx,
                &NewAudit {
                    project_id: Some(caller.project),
                    actor: actor(caller),
                    event_name: "release.claim.rejected",
                    payload: json!({"schema_version":1,"reason":reason}),
                    occurred_at: self.clock.now(),
                },
            )
            .await
            .map_err(read_error)?;
        }
        tx.commit().await.map_err(read_error)?;
        outcome
    }

    pub(super) async fn record_report(
        &self,
        caller: &DeployCaller,
        report: ReportRequest,
    ) -> Result<ReportOutcome, GuardError> {
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        let row = locked(
            &mut tx,
            caller.project,
            "ra.operation_key = $2",
            None,
            Some(&report.operation_key),
        )
        .await?
        .ok_or(GuardError::OperationNotFound)?;
        check_pin(&row, caller)?;
        let consumer: Option<String> = get(&row, "workflow_run_id")?;
        let attempt: Option<i32> = get(&row, "workflow_run_attempt")?;
        if consumer.as_deref() != Some(report.workflow_run_id.as_str())
            || attempt != Some(report.workflow_run_attempt)
        {
            return Err(GuardError::OperationMismatch);
        }
        let digest: String = get(&row, "image_digest")?;
        let refusal = refusal(&report, &digest);
        let result = stored_result(&report, refusal.as_deref());
        match operation_state(get(&row, "operation_state")?)? {
            OperationState::Dispatched => {}
            OperationState::Confirmed | OperationState::Failed
                if get::<Option<Value>>(&row, "result")?.as_ref() == Some(&result) =>
            {
                return Ok(ReportOutcome::Duplicate);
            }
            _ => return Err(GuardError::OperationMismatch),
        }
        let now = self.clock.now();
        let state = if refusal.is_none() {
            "confirmed"
        } else {
            "failed"
        };
        sqlx::query("UPDATE olympus.operation SET state = $2::olympus.operation_state, result = $3, updated_at = $4 WHERE id = $1")
            .bind(get::<Uuid>(&row, "operation_id")?)
            .bind(state)
            .bind(result)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        let outcome = if refusal.is_none() {
            sqlx::query("UPDATE olympus.release_target SET base_digest = $3, updated_at = $4 WHERE project_id = $1 AND target_id = $2")
                .bind(caller.project.as_uuid())
                .bind(get::<String>(&row, "target")?)
                .bind(&report.observed_digest)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(read_error)?;
            event(&mut tx, caller, &row, "release.deployment.confirmed", now).await?;
            start_observation(&mut tx, self.clock.as_ref(), &report, &row).await?;
            ReportOutcome::Confirmed
        } else {
            ReportOutcome::Failed
        };
        tx.commit().await.map_err(read_error)?;
        Ok(outcome)
    }
}

/// Why the report does not confirm the rollout.
fn refusal(report: &ReportRequest, digest: &str) -> Option<String> {
    let reason = if !report.succeeded {
        return Some(
            report
                .reason
                .clone()
                .unwrap_or_else(|| "rollout_failed".into()),
        );
    } else if report.observed_digest.as_deref() != Some(digest) {
        "digest_mismatch_after_rollout"
    } else if !report.healthy {
        "unhealthy"
    } else if report.rollout_completed_at.is_none() {
        "rollout_incomplete"
    } else {
        return None;
    };
    Some(reason.into())
}

/// The report fields. `reported_reason` keeps what was sent, so a repeat compares equal.
fn stored_result(report: &ReportRequest, reason: Option<&str>) -> Value {
    json!({"operation_key":report.operation_key,"workflow_run_id":report.workflow_run_id,
        "workflow_run_attempt":report.workflow_run_attempt,
        "outcome":if report.succeeded {"succeeded"} else {"failed"},
        "observed_generation":report.observed_generation,"observed_digest":report.observed_digest,
        "rollout_completed_at":report.rollout_completed_at.map(|at| at.to_rfc3339_opts(SecondsFormat::AutoSi, true)),
        "health":if report.healthy {"healthy"} else {"unhealthy"},
        "reason":reason,"reported_reason":report.reason})
}
