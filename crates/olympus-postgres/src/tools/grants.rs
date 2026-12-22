//! Issuing and revoking grants, and the protected paths of a project.

use chrono::{TimeDelta, Utc};
use olympus_app::{
    execution::Claim,
    tools::{GrantError, ProtectError},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{AttemptId, ProjectId},
    tools::{
        CI_ENVIRONMENT, OperationKind, OperationRole, ProtectedPaths, ToolGrant, role_operations,
    },
};
use serde_json::json;
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::{PgToolLedger, audit_event, claim_is_live, lock_claim};
use crate::{ids::new_id, storage::StorageError};

const TTL_SECONDS: std::ops::RangeInclusive<i64> = 60..=4 * 3600;

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> GrantError {
    GrantError::Adapter(Box::new(error))
}

/// Reads a stored word back into the enum that wrote it.
pub(super) fn word<T: serde::de::DeserializeOwned>(word: String) -> Result<T, sqlx::Error> {
    serde_json::from_value(serde_json::Value::String(word))
        .map_err(|error| sqlx::Error::Decode(Box::new(error)))
}

fn decode(row: &PgRow) -> Result<ToolGrant, sqlx::Error> {
    let operations: Vec<String> = row.try_get("operations")?;
    Ok(ToolGrant {
        id: row.try_get("id")?,
        project_id: ProjectId(row.try_get("project_id")?),
        attempt_id: AttemptId(row.try_get("attempt_id")?),
        role: word(row.try_get("role")?)?,
        repository: row.try_get("repository")?,
        environments: row.try_get("environments")?,
        operations: operations
            .into_iter()
            .map(word::<OperationKind>)
            .collect::<Result<_, _>>()?,
        version: row.try_get("version")?,
        expires_at: row.try_get::<chrono::DateTime<Utc>, _>("expires_at")?,
        revoked_at: row.try_get("revoked_at")?,
    })
}

/// The grant with the id, of any project.
pub(super) async fn find(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Option<ToolGrant>, sqlx::Error> {
    sqlx::query("SELECT * FROM olympus.tool_grant WHERE id=$1")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .as_ref()
        .map(decode)
        .transpose()
}

fn is_repository(repository: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    };
    repository
        .split_once('/')
        .is_some_and(|(owner, name)| part(owner) && part(name))
}

impl PgToolLedger {
    pub(super) async fn issue(
        &self,
        actor: &Actor,
        claim: &Claim,
        role: OperationRole,
        repository: &str,
        ttl: TimeDelta,
    ) -> Result<ToolGrant, GrantError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        lock_claim(&mut tx, claim).await.map_err(adapter)?;
        // After the locks, so that a wait for them cannot hide the end of the lease.
        let now = self.clock.now();
        if !claim_is_live(&mut tx, claim, now).await.map_err(adapter)? {
            return Err(GrantError::LeaseLost);
        }
        if !is_repository(repository) {
            return Err(GrantError::InvalidRepository);
        }
        if ttl < TimeDelta::seconds(*TTL_SECONDS.start())
            || ttl > TimeDelta::seconds(*TTL_SECONDS.end())
        {
            return Err(GrantError::TtlOutOfRange);
        }
        let protected: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.project_protected_path WHERE project_id=$1)",
        )
        .bind(claim.project_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(adapter)?;
        if !protected {
            return Err(GrantError::NoProtectedPaths);
        }
        let existing = sqlx::query("SELECT * FROM olympus.tool_grant WHERE attempt_id=$1")
            .bind(claim.attempt_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(adapter)?;
        if let Some(row) = existing {
            let grant = decode(&row).map_err(adapter)?;
            return if grant.role == role && grant.repository == repository {
                Ok(grant)
            } else {
                Err(GrantError::Conflict)
            };
        }

        let id = new_id();
        let operations: Vec<&str> = role_operations(role).iter().map(|op| op.as_str()).collect();
        let row = sqlx::query(
            "INSERT INTO olympus.tool_grant (id,project_id,run_id,step_id,attempt_id,role,\
             repository,environments,operations,version,issued_by,issued_at,expires_at) \
             SELECT $1,r.project_id,r.id,$3,$4,$5,$6,$7,$8,r.source_revision,$9,$10,$11 \
             FROM olympus.run r WHERE r.id=$2 RETURNING *",
        )
        .bind(id)
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(claim.attempt_id.as_uuid())
        .bind(role.as_str())
        .bind(repository)
        .bind(vec![CI_ENVIRONMENT])
        .bind(operations)
        .bind(actor.as_history_string())
        .bind(now)
        .bind(now + ttl)
        .fetch_one(&mut *tx)
        .await
        .map_err(adapter)?;
        let payload = json!({
            "schema_version": 1,
            "grant_id": id,
            "attempt_id": claim.attempt_id,
            "role": role.as_str(),
            "repository": repository,
        });
        audit_event(
            &mut tx,
            actor,
            claim.project_id,
            "tool.grant.issued",
            payload,
            now,
        )
        .await
        .map_err(adapter)?;
        let grant = decode(&row).map_err(adapter)?;
        tx.commit().await.map_err(adapter)?;
        Ok(grant)
    }

    pub(super) async fn revoke(
        &self,
        actor: &Actor,
        project: ProjectId,
        grant: Uuid,
    ) -> Result<bool, StorageError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await?;
        let revoked = sqlx::query(
            "UPDATE olympus.tool_grant SET revoked_at=$3 \
             WHERE id=$1 AND project_id=$2 AND revoked_at IS NULL AND expires_at>$3",
        )
        .bind(grant)
        .bind(project.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if revoked {
            let payload = json!({"schema_version": 1, "grant_id": grant});
            audit_event(&mut tx, actor, project, "tool.grant.revoked", payload, now).await?;
        }
        tx.commit().await?;
        Ok(revoked)
    }

    pub(super) async fn protect(
        &self,
        actor: &Actor,
        project: ProjectId,
        pattern: &str,
    ) -> Result<bool, ProtectError> {
        fn failed(error: impl std::error::Error + Send + Sync + 'static) -> ProtectError {
            ProtectError::Adapter(Box::new(error))
        }
        ProtectedPaths::new(&[pattern.to_owned()]).map_err(ProtectError::InvalidPattern)?;
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(failed)?;
        let added = sqlx::query(
            "INSERT INTO olympus.project_protected_path (project_id,pattern,added_by,created_at) \
             VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
        )
        .bind(project.as_uuid())
        .bind(pattern)
        .bind(actor.as_history_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(failed)?
        .rows_affected()
            == 1;
        if added {
            let payload = json!({"schema_version": 1, "pattern": pattern});
            let event = "tool.protected_path.added";
            audit_event(&mut tx, actor, project, event, payload, now)
                .await
                .map_err(failed)?;
        }
        tx.commit().await.map_err(failed)?;
        Ok(added)
    }
}
