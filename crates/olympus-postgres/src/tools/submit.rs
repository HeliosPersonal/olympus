//! Accepting a call and taking it for performing.

use chrono::{DateTime, Utc};
use olympus_app::{
    execution::Claim,
    tools::{Submission, Taken, ToolCall},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{AttemptId, ProjectId, RunId, StepId},
    tools::{
        CallFacts, Operation, OperationRole, TargetFacts, ToolDenied, ToolRequest, authorize,
        check_target,
    },
    workflow::role_branch::integration_branch_name,
};
use sqlx::{PgConnection, Row, types::Json};
use uuid::Uuid;

use super::{PgToolLedger, audit_event, claim_is_live, denial, grants, lock_claim};
use crate::{ids::new_id, storage::StorageError};

const DENIED: &str = "tool.operation.denied";

/// The branch that the run and role own.
async fn branch(
    conn: &mut PgConnection,
    claim: &Claim,
    role: OperationRole,
) -> Result<Option<String>, sqlx::Error> {
    if role == OperationRole::Integration {
        let task_key: Option<String> = sqlx::query_scalar(
            "SELECT t.task_key FROM olympus.run r JOIN olympus.task t \
             ON t.id=r.task_id AND t.project_id=r.project_id WHERE r.id=$1 AND r.project_id=$2",
        )
        .bind(claim.run_id.as_uuid())
        .bind(claim.project_id.as_uuid())
        .fetch_optional(conn)
        .await?;
        return Ok(task_key.and_then(|key| integration_branch_name(&key, claim.run_id)));
    }
    sqlx::query_scalar(
        "SELECT branch FROM olympus.role_branch WHERE run_id=$1 AND project_id=$2 AND role=$3",
    )
    .bind(claim.run_id.as_uuid())
    .bind(claim.project_id.as_uuid())
    .bind(role.as_str())
    .fetch_optional(conn)
    .await
}

/// The head and the flagged paths of the push of the branch whose operation was confirmed
/// last. A call that joined an older push ended later, so its own end does not count.
pub(super) async fn newest_push(
    conn: &mut PgConnection,
    run: Uuid,
    role: OperationRole,
    repository: &str,
) -> Result<Option<(String, Option<Json<Vec<String>>>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT c.result->>'sha',c.result->'flagged' FROM olympus.tool_call c \
         LEFT JOIN olympus.operation o ON o.id=c.operation_id \
         WHERE c.run_id=$1 AND c.role=$2 AND c.repository=$3 AND c.operation='git_push' \
         AND c.state='succeeded' \
         ORDER BY coalesce(o.updated_at,c.finished_at) DESC,coalesce(o.id,c.id) DESC LIMIT 1",
    )
    .bind(run)
    .bind(role.as_str())
    .bind(repository)
    .fetch_optional(conn)
    .await
}

/// What the run and role pushed last and opened.
async fn target_facts(
    conn: &mut PgConnection,
    claim: &Claim,
    request: &ToolRequest,
) -> Result<TargetFacts, sqlx::Error> {
    let run = claim.run_id.as_uuid();
    let pushed_head = newest_push(conn, run, request.role, &request.repository)
        .await?
        .map(|(head, _)| head);
    let row: Option<(i32, String)> = sqlx::query_as(
        "SELECT number,repository FROM olympus.pull_request WHERE run_id=$1 AND role=$2",
    )
    .bind(claim.run_id.as_uuid())
    .bind(request.role.as_str())
    .fetch_optional(conn)
    .await?;
    // An update needs the row of the granted repository. Opening must see any row.
    let updates = matches!(request.operation, Operation::PrUpdate { .. });
    let pull_request = row
        .filter(|(_, repository)| !updates || *repository == request.repository)
        .map(|(number, _)| number);
    Ok(TargetFacts {
        pushed_head,
        pull_request,
    })
}

/// What a call holds of its step, attempt and grant.
pub(super) struct Step {
    pub id: Uuid,
    pub attempt: Uuid,
    pub grant: Uuid,
    pub fencing_token: i64,
}

/// The step as it is now, and why the call may not write any more.
pub(super) struct Standing {
    pub node_key: String,
    pub iteration: i32,
    pub source_revision: String,
    pub denied: Option<ToolDenied>,
}

pub(super) async fn standing(
    conn: &mut PgConnection,
    held: &Step,
    now: DateTime<Utc>,
) -> Result<Standing, sqlx::Error> {
    let step = sqlx::query(
        "SELECT s.node_key,s.iteration,r.source_revision, \
         s.status='claimed' AND s.fencing_token=$2 AND s.lease_expires_at>$3 \
         AND a.status='started' AS live \
         FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id \
         JOIN olympus.attempt a ON a.id=$4 AND a.step_id=s.id WHERE s.id=$1",
    )
    .bind(held.id)
    .bind(held.fencing_token)
    .bind(now)
    .bind(held.attempt)
    .fetch_one(&mut *conn)
    .await?;
    // A step that lost its lease has no expiry, so the comparison can be null.
    let live: Option<bool> = step.try_get("live")?;
    let grant = grants::find(conn, held.grant).await?;
    let denied = match grant {
        _ if live != Some(true) => Some(ToolDenied::LeaseLost),
        None => Some(ToolDenied::GrantMissing),
        Some(grant) if grant.expires_at <= now => Some(ToolDenied::GrantExpired),
        Some(grant) if grant.revoked_at.is_some() => Some(ToolDenied::GrantRevoked),
        Some(_) => None,
    };
    Ok(Standing {
        node_key: step.try_get("node_key")?,
        iteration: step.try_get("iteration")?,
        source_revision: step.try_get("source_revision")?,
        denied,
    })
}

impl PgToolLedger {
    /// One transaction. A denial commits only its audit event.
    pub(super) async fn accept(
        &self,
        actor: &Actor,
        claim: &Claim,
        request: &ToolRequest,
    ) -> Result<Submission, StorageError> {
        let mut tx = self.pool.begin().await?;
        lock_claim(&mut tx, claim).await?;
        let now = self.clock.now();
        let claim_live = claim_is_live(&mut tx, claim, now).await?;
        let grant = grants::find(&mut tx, request.grant_id).await?;
        let branch = branch(&mut tx, claim, request.role).await?;
        let facts = CallFacts {
            actor,
            claim_live,
            project_id: claim.project_id,
            run_id: claim.run_id,
            attempt_id: claim.attempt_id,
            grant: grant.as_ref(),
            branch: branch.as_deref(),
        };
        let mut denied = authorize(&facts, request, now).err();
        if denied.is_none() {
            let stored = sqlx::query(
                "SELECT id,state,request FROM olympus.tool_call \
                 WHERE attempt_id=$1 AND request_id=$2",
            )
            .bind(claim.attempt_id.as_uuid())
            .bind(&request.request_id)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(row) = stored {
                let Json(before): Json<ToolRequest> = row.try_get("request")?;
                if before == *request {
                    return Ok(Submission::Existing {
                        id: row.try_get("id")?,
                        state: row.try_get("state")?,
                    });
                }
                denied = Some(ToolDenied::RequestIdConflict);
            }
        }
        if denied.is_none() {
            let target = target_facts(&mut tx, claim, request).await?;
            denied = check_target(&request.operation, &target).err();
        }
        if let Some(denied) = denied {
            let payload = denial(
                &denied,
                request,
                claim.run_id.as_uuid(),
                claim.attempt_id.as_uuid(),
            );
            audit_event(&mut tx, actor, claim.project_id, DENIED, payload, now).await?;
            tx.commit().await?;
            return Ok(Submission::Denied(denied));
        }

        let id = new_id();
        sqlx::query(
            "INSERT INTO olympus.tool_call (id,project_id,run_id,step_id,attempt_id,grant_id,\
             fencing_token,request_id,role,operation,repository,request,state,created_at,\
             updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'accepted',$13,$13)",
        )
        .bind(id)
        .bind(claim.project_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(claim.attempt_id.as_uuid())
        .bind(request.grant_id)
        .bind(claim.fencing_token)
        .bind(&request.request_id)
        .bind(request.role.as_str())
        .bind(request.operation.kind().as_str())
        .bind(&request.repository)
        .bind(Json(request))
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Submission::Accepted(id))
    }

    /// Takes the oldest accepted call that no one else holds. Its lease and grant are checked
    /// again.
    pub(super) async fn take(&self, actor: &Actor) -> Result<Option<Taken>, StorageError> {
        let mut tx = self.pool.begin().await?;
        let Some(row) = sqlx::query(
            "SELECT id,project_id,run_id,step_id,attempt_id,grant_id,fencing_token,request \
             FROM olympus.tool_call WHERE state='accepted' ORDER BY created_at,id LIMIT 1 \
             FOR UPDATE SKIP LOCKED",
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        let id: Uuid = row.try_get("id")?;
        let project_id = ProjectId(row.try_get("project_id")?);
        let run_id = RunId(row.try_get("run_id")?);
        let step_id = StepId(row.try_get("step_id")?);
        let attempt_id = AttemptId(row.try_get("attempt_id")?);
        let fencing_token: i64 = row.try_get("fencing_token")?;
        let Json(request): Json<ToolRequest> = row.try_get("request")?;
        let now = self.clock.now();
        let step = Step {
            id: step_id.as_uuid(),
            attempt: attempt_id.as_uuid(),
            grant: row.try_get("grant_id")?,
            fencing_token,
        };
        let standing = standing(&mut tx, &step, now).await?;
        let denied = standing.denied;
        let (state, finished_at) = match &denied {
            Some(_) => ("denied", Some(now)),
            None => ("performing", None),
        };
        sqlx::query(
            "UPDATE olympus.tool_call SET state=$2,denial_reason=$3,finished_at=$4,updated_at=$5 \
             WHERE id=$1",
        )
        .bind(id)
        .bind(state)
        .bind(denied.as_ref().map(ToolDenied::label))
        .bind(finished_at)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        let taken = match denied {
            Some(denied) => {
                let payload = denial(&denied, &request, run_id.as_uuid(), attempt_id.as_uuid());
                audit_event(&mut tx, actor, project_id, DENIED, payload, now).await?;
                Taken::Denied { id, denied }
            }
            None => Taken::Call(Box::new(ToolCall {
                id,
                project_id,
                run_id,
                step_id,
                attempt_id,
                node_key: standing.node_key,
                iteration: standing.iteration,
                source_revision: standing.source_revision,
                request,
            })),
        };
        tx.commit().await?;
        Ok(Some(taken))
    }
}
