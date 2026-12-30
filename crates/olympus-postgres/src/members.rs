//! PostgreSQL adapter of member administration.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::members::{MemberAdmin, MemberError, MemberView, NewObserver};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId},
};
use sqlx::{PgConnection, PgPool, Row};

use crate::{
    ids::new_id,
    storage::audit::{NewAudit, append},
};

/// Implements [`MemberAdmin`] on one pool.
pub struct PgMemberAdmin {
    pool: PgPool,
}

impl PgMemberAdmin {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> MemberError {
    MemberError::Other(Box::new(error))
}

/// Locks the member and refuses anyone but an observer, so no write can remove the owner.
async fn lock_observer(conn: &mut PgConnection, member: MemberId) -> Result<(), MemberError> {
    let role: Option<String> =
        sqlx::query_scalar("SELECT role::text FROM member WHERE id=$1 FOR UPDATE")
            .bind(member.as_uuid())
            .fetch_optional(conn)
            .await
            .map_err(other)?;
    match role.as_deref() {
        Some("observer") => Ok(()),
        Some(_) => Err(MemberError::OwnerImmutable),
        None => Err(MemberError::NotFound),
    }
}

#[async_trait]
impl MemberAdmin for PgMemberAdmin {
    async fn list(&self) -> Result<Vec<MemberView>, MemberError> {
        let rows = sqlx::query("SELECT m.id, m.display_name, m.role::text AS role, m.status::text AS status, ARRAY(SELECT g.project_id FROM project_grant g WHERE g.member_id=m.id AND g.revoked_at IS NULL ORDER BY g.project_id) AS project_ids FROM member m ORDER BY (m.role <> 'owner'), m.display_name, m.id")
            .fetch_all(&self.pool)
            .await
            .map_err(other)?;
        rows.iter()
            .map(|row| {
                Ok(MemberView {
                    id: MemberId::from_uuid(row.try_get("id").map_err(other)?),
                    display_name: row.try_get("display_name").map_err(other)?,
                    role: row.try_get("role").map_err(other)?,
                    status: row.try_get("status").map_err(other)?,
                    project_ids: row
                        .try_get::<Vec<uuid::Uuid>, _>("project_ids")
                        .map_err(other)?
                        .into_iter()
                        .map(ProjectId::from_uuid)
                        .collect(),
                })
            })
            .collect()
    }

    async fn create_observer(
        &self,
        owner: MemberId,
        member: NewObserver,
        now: DateTime<Utc>,
    ) -> Result<MemberId, MemberError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let id = new_id();
        sqlx::query(
            "INSERT INTO member(id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,'observer')",
        )
        .bind(id)
        .bind(&member.issuer)
        .bind(&member.subject)
        .bind(&member.display_name)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error.as_database_error() {
            Some(database) if database.is_unique_violation() => MemberError::Exists,
            _ => other(error),
        })?;
        for project in member.project_ids {
            sqlx::query("INSERT INTO project_grant(member_id,project_id) VALUES ($1,$2)")
                .bind(id)
                .bind(project.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(|_| MemberError::InvalidProject)?;
        }
        let audit = NewAudit {
            project_id: None,
            actor: Actor::Owner(owner),
            event_name: "auth.member.created",
            payload: serde_json::json!({"member_id":id.to_string()}),
            occurred_at: now,
        };
        append(&mut tx, &audit).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(MemberId::from_uuid(id))
    }

    async fn revoke(
        &self,
        owner: MemberId,
        member: MemberId,
        now: DateTime<Utc>,
    ) -> Result<(), MemberError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_observer(&mut tx, member).await?;
        sqlx::query("UPDATE member SET status='revoked',revoked_at=$2,updated_at=$2 WHERE id=$1")
            .bind(member.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        sqlx::query(
            "UPDATE project_grant SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL",
        )
        .bind(member.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(other)?;
        sqlx::query("UPDATE session SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL")
            .bind(member.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let audit = NewAudit {
            project_id: None,
            actor: Actor::Owner(owner),
            event_name: "auth.member.revoked",
            payload: serde_json::json!({"member_id":member.to_string()}),
            occurred_at: now,
        };
        append(&mut tx, &audit).await.map_err(other)?;
        tx.commit().await.map_err(other)
    }

    async fn set_observer_projects(
        &self,
        owner: MemberId,
        member: MemberId,
        projects: Vec<ProjectId>,
        now: DateTime<Utc>,
    ) -> Result<(), MemberError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        lock_observer(&mut tx, member).await?;
        // The row is locked above, so a revoke cannot commit between this read and the grants.
        let revoked: bool =
            sqlx::query_scalar("SELECT status::text = 'revoked' FROM member WHERE id=$1")
                .bind(member.as_uuid())
                .fetch_one(&mut *tx)
                .await
                .map_err(other)?;
        if revoked {
            return Err(MemberError::Revoked);
        }
        let old: Vec<ProjectId> = sqlx::query_scalar("SELECT project_id FROM project_grant WHERE member_id=$1 AND revoked_at IS NULL ORDER BY project_id")
            .bind(member.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .map_err(other)?
            .into_iter()
            .map(ProjectId::from_uuid)
            .collect();
        sqlx::query(
            "UPDATE project_grant SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL",
        )
        .bind(member.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(other)?;
        for project in &projects {
            sqlx::query("INSERT INTO project_grant(member_id,project_id) VALUES ($1,$2) ON CONFLICT (member_id,project_id) DO UPDATE SET revoked_at=NULL")
                .bind(member.as_uuid())
                .bind(project.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(|_| MemberError::InvalidProject)?;
        }
        let audit = NewAudit {
            project_id: None,
            actor: Actor::Owner(owner),
            event_name: "auth.member.role_changed",
            payload: serde_json::json!({"member_id":member,"old":{"role":"observer","project_ids":old},"new":{"role":"observer","project_ids":projects}}),
            occurred_at: now,
        };
        append(&mut tx, &audit).await.map_err(other)?;
        tx.commit().await.map_err(other)
    }
}
