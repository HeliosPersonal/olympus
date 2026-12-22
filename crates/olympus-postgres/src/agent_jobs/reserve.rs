//! Reserving the Job row and the provider account of an attempt.

use chrono::{DateTime, Utc};
use olympus_app::agent_jobs::ports::{JobRequest, JobRow, JobState, Reservation, job_ids};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_jobs::{Grant, JobDenied, authorize, job_name, operation_key},
    clock::Clock,
    domain::actor::Actor,
    ids::ProjectId,
};
use serde_json::json;
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

use super::{SELECT_JOB, claim_is_live, claim_ref, decode};
use crate::storage::{
    StorageError,
    audit::{self, NewAudit},
};

/// One transaction. Locks the run, the step and the account, always in this order.
pub(super) async fn reserve(
    pool: &PgPool,
    clock: &dyn Clock,
    actor: &Actor,
    request: &JobRequest<'_>,
    namespace: &str,
) -> Result<Reservation, StorageError> {
    let claim = request.claim;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT 1 FROM olympus.run WHERE id=$1 FOR KEY SHARE")
        .bind(claim.run_id.as_uuid())
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT 1 FROM olympus.step WHERE id=$1 FOR UPDATE")
        .bind(claim.step_id.as_uuid())
        .execute(&mut *tx)
        .await?;
    // After the locks, so that a wait for them cannot hide the end of the lease.
    let now = clock.now();
    let own = sqlx::query(&format!("{SELECT_JOB} WHERE j.attempt_id=$1"))
        .bind(claim.attempt_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await?
        .as_ref()
        .map(decode)
        .transpose()?;
    let finished = own.as_ref().is_some_and(|r| r.state == JobState::Finished);
    if finished || !claim_is_live(&mut tx, &claim_ref(claim), now).await? {
        return Ok(Reservation::LeaseLost);
    }

    let env = request.envelope;
    let grant = load_grant(&mut tx, request.grant_id).await?;
    let revision: Option<i32> = sqlx::query_scalar(
        "SELECT max(revision) FROM olympus.egress_allowlist_revision \
         WHERE project_id=$1 AND role=$2",
    )
    .bind(claim.project_id.as_uuid())
    .bind(env.role.as_str())
    .fetch_one(&mut *tx)
    .await?;
    let ids = job_ids(claim);
    let allowed = authorize(&ids, env, namespace, grant.as_ref(), revision, now);
    let revision = match (allowed, revision) {
        (Ok(()), Some(revision)) => revision,
        (Ok(()), None) => {
            let denied = JobDenied::NoEgressAllowlist(env.role);
            return deny(tx, actor, request, denied, now).await;
        }
        (Err(denied), _) => return deny(tx, actor, request, denied, now).await,
    };

    if let Some(own) = own {
        return Ok(Reservation::Held(own));
    }
    let previous = sqlx::query(&format!(
        "{SELECT_JOB} WHERE j.step_id=$1 AND j.state<>'finished' \
         ORDER BY j.created_at,j.attempt_id LIMIT 1"
    ))
    .bind(claim.step_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(previous) = previous {
        return Ok(Reservation::Previous(decode(&previous)?));
    }

    let Some((account, secret_ref)) = free_account(&mut tx, claim.project_id, env).await? else {
        let has = |status| has_account(claim.project_id, env, status);
        if has("active").fetch_one(&mut *tx).await? {
            return Ok(Reservation::NoCapacity);
        }
        if has("auth_expired").fetch_one(&mut *tx).await? {
            return Ok(Reservation::AccountExpired);
        }
        return deny(tx, actor, request, JobDenied::NoAccount, now).await;
    };
    let row = JobRow {
        attempt_id: claim.attempt_id,
        project_id: claim.project_id,
        run_id: claim.run_id,
        step_id: claim.step_id,
        job_name: job_name(claim.attempt_id),
        operation_key: operation_key(
            claim.run_id,
            &claim.node_key,
            claim.iteration,
            claim.attempt_no,
        ),
        secret_ref,
        egress_revision: revision,
        state: JobState::Reserved,
        created_at: now,
    };
    let inputs: Vec<Uuid> = env
        .workspace_bundle
        .iter()
        .chain(&env.inputs)
        .map(|artifact| artifact.artifact_id.as_uuid())
        .collect();
    sqlx::query(
        "INSERT INTO olympus.agent_job (attempt_id,project_id,run_id,step_id,account_id,grant_id,\
         role,namespace,operation_key,job_name,egress_revision,input_artifact_ids,state,created_at,\
         updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14)",
    )
    .bind(row.attempt_id.as_uuid())
    .bind(row.project_id.as_uuid())
    .bind(row.run_id.as_uuid())
    .bind(row.step_id.as_uuid())
    .bind(account)
    .bind(request.grant_id)
    .bind(env.role.as_str())
    .bind(namespace)
    .bind(&row.operation_key)
    .bind(&row.job_name)
    .bind(revision)
    .bind(inputs)
    .bind(row.state.as_str())
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Reservation::Held(row))
}

async fn load_grant(conn: &mut PgConnection, id: Uuid) -> Result<Option<Grant>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT project_id,namespace,roles,expires_at,revoked_at \
         FROM olympus.execution_grant WHERE id=$1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let roles: Vec<String> = row.try_get("roles")?;
    Ok(Some(Grant {
        project_id: ProjectId(row.try_get("project_id")?),
        namespace: row.try_get("namespace")?,
        roles: roles
            .iter()
            .map(|role| role.parse())
            .collect::<Result<_, _>>()
            .map_err(|error| sqlx::Error::Decode(Box::new(error)))?,
        expires_at: row.try_get("expires_at")?,
        revoked_at: row.try_get("revoked_at")?,
    }))
}

/// The id and the Secret name of the first active account without an unfinished Job. Its row
/// is locked before the check, so that two attempts cannot both find it free.
async fn free_account(
    conn: &mut PgConnection,
    project: ProjectId,
    env: &TaskEnvelope,
) -> Result<Option<(Uuid, String)>, sqlx::Error> {
    let candidates: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM olympus.provider_account \
         WHERE project_id=$1 AND client=$2 AND status='active' ORDER BY name",
    )
    .bind(project.as_uuid())
    .bind(env.client.as_str())
    .fetch_all(&mut *conn)
    .await?;
    for id in candidates {
        let locked: Option<String> = sqlx::query_scalar(
            "SELECT secret_ref FROM olympus.provider_account \
             WHERE id=$1 AND status='active' FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
        let Some(secret_ref) = locked else { continue };
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.agent_job \
             WHERE account_id=$1 AND state<>'finished')",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
        if !busy {
            return Ok(Some((id, secret_ref)));
        }
    }
    Ok(None)
}

type Exists<'q> = sqlx::query::QueryScalar<'q, sqlx::Postgres, bool, sqlx::postgres::PgArguments>;

fn has_account<'q>(project: ProjectId, env: &TaskEnvelope, status: &'q str) -> Exists<'q> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM olympus.provider_account \
         WHERE project_id=$1 AND client=$2 AND status=$3)",
    )
    .bind(project.as_uuid())
    .bind(env.client.as_str())
    .bind(status)
}

/// Records the denial and commits.
async fn deny(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    actor: &Actor,
    request: &JobRequest<'_>,
    denied: JobDenied,
    now: DateTime<Utc>,
) -> Result<Reservation, StorageError> {
    let claim = request.claim;
    let event = NewAudit {
        project_id: Some(claim.project_id),
        actor: actor.clone(),
        event_name: "agent.job.denied",
        payload: json!({
            "schema_version": 1,
            "reason": denied.label(),
            "run_id": claim.run_id,
            "attempt_id": claim.attempt_id,
            "role": request.envelope.role,
        }),
        occurred_at: now,
    };
    audit::append(&mut tx, &event).await?;
    tx.commit().await?;
    Ok(Reservation::Denied(denied))
}
