//! PostgreSQL adapter of member administration.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::members::{MemberAdmin, MemberError, NewObserver};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId},
};
use sqlx::PgPool;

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

#[async_trait]
impl MemberAdmin for PgMemberAdmin {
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
        .map_err(other)?;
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
        sqlx::query("UPDATE member SET status='revoked',revoked_at=$2,updated_at=$2 WHERE id=$1 AND role='observer'")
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
        let role: Option<String> =
            sqlx::query_scalar("SELECT role::text FROM member WHERE id=$1 FOR UPDATE")
                .bind(member.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(other)?;
        match role {
            Some(role) if role == "observer" => {}
            Some(_) => return Err(MemberError::OwnerImmutable),
            None => return Err(MemberError::NotFound),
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
