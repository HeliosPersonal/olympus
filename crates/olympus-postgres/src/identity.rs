//! PostgreSQL adapter of the identity port.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::identity::{
    ClaimOwner, IdentityError, IdentityStore, KnownMember, LoginAttempt, NewLoginAttempt,
    NewSession, SessionMember, SessionRecord,
};
use olympus_domain::{
    domain::{actor::Actor, member::MemberRole},
    ids::{MemberId, ProjectId},
};
use sqlx::{PgPool, Row, postgres::PgRow};

use crate::{
    ids::new_id,
    storage::audit::{NewAudit, append},
};

/// The active member registered for an OIDC subject.
pub async fn lookup_member(
    pool: &PgPool,
    issuer: &str,
    subject: &str,
) -> Result<Option<MemberId>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM member WHERE issuer = $1 AND subject = $2 AND status = 'active'",
    )
    .bind(issuer)
    .bind(subject)
    .fetch_optional(pool)
    .await
    .map(|id: Option<uuid::Uuid>| id.map(MemberId::from_uuid))
}

pub struct PgIdentity {
    pool: PgPool,
}

impl PgIdentity {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn member_role(role: &str) -> MemberRole {
    if role == "owner" {
        MemberRole::Owner
    } else {
        MemberRole::Observer
    }
}

fn session_record(row: &PgRow) -> Result<SessionRecord, sqlx::Error> {
    let member = match row.try_get::<Option<uuid::Uuid>, _>("member_id")? {
        Some(id) => Some(SessionMember {
            id: MemberId::from_uuid(id),
            display_name: row.try_get("display_name")?,
            role: member_role(&row.try_get::<String, _>("role")?),
            active: row.try_get("active")?,
        }),
        None => None,
    };
    Ok(SessionRecord {
        id: row.try_get("id")?,
        csrf_token: row.try_get("csrf_token")?,
        auth_time: row.try_get("auth_time")?,
        expires_at: row.try_get("expires_at")?,
        pending_issuer: row.try_get("pending_issuer")?,
        pending_subject: row.try_get("pending_subject")?,
        member,
    })
}

#[async_trait]
impl IdentityStore for PgIdentity {
    async fn session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<Option<SessionRecord>, IdentityError> {
        let row = sqlx::query("SELECT s.id,s.csrf_token,s.auth_time,s.expires_at,s.pending_issuer,s.pending_subject,m.id AS member_id,m.display_name,m.role::text AS role,m.status='active' AS active FROM session s LEFT JOIN member m ON m.id=s.member_id WHERE s.token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>$2")
            .bind(token_hash)
            .bind(now)
            .fetch_optional(&self.pool)
            .await
            .map_err(IdentityError::new)?;
        row.map(|row| session_record(&row))
            .transpose()
            .map_err(IdentityError::new)
    }

    async fn project_grants(&self, member: MemberId) -> Result<Vec<ProjectId>, IdentityError> {
        let ids = sqlx::query_scalar(
            "SELECT project_id FROM project_grant WHERE member_id=$1 AND revoked_at IS NULL",
        )
        .bind(member.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(IdentityError::new)?;
        Ok(ids.into_iter().map(ProjectId::from_uuid).collect())
    }

    async fn member_by_subject(
        &self,
        issuer: &str,
        subject: &str,
    ) -> Result<Option<KnownMember>, IdentityError> {
        let member: Option<(uuid::Uuid, String)> =
            sqlx::query_as("SELECT id,status::text FROM member WHERE issuer=$1 AND subject=$2")
                .bind(issuer)
                .bind(subject)
                .fetch_optional(&self.pool)
                .await
                .map_err(IdentityError::new)?;
        Ok(member.map(|(id, status)| KnownMember {
            id: MemberId::from_uuid(id),
            active: status == "active",
        }))
    }

    async fn begin_login(&self, attempt: NewLoginAttempt) -> Result<(), IdentityError> {
        sqlx::query("INSERT INTO login_attempt (state,nonce,code_verifier,return_to,reauth,created_at,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7)")
            .bind(attempt.state)
            .bind(attempt.nonce)
            .bind(attempt.code_verifier)
            .bind(attempt.return_to)
            .bind(attempt.reauth)
            .bind(attempt.created_at)
            .bind(attempt.expires_at)
            .execute(&self.pool)
            .await
            .map_err(IdentityError::new)?;
        Ok(())
    }

    async fn consume_login(
        &self,
        state: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<LoginAttempt>, IdentityError> {
        let row = sqlx::query("UPDATE login_attempt SET consumed_at=$2 WHERE state=$1 AND consumed_at IS NULL AND expires_at>$2 RETURNING nonce,code_verifier,return_to")
            .bind(state)
            .bind(now)
            .fetch_optional(&self.pool)
            .await
            .map_err(IdentityError::new)?;
        row.map(|row| -> Result<_, sqlx::Error> {
            Ok(LoginAttempt {
                nonce: row.try_get("nonce")?,
                code_verifier: row.try_get("code_verifier")?,
                return_to: row.try_get("return_to")?,
            })
        })
        .transpose()
        .map_err(IdentityError::new)
    }

    async fn record_login_rejected(
        &self,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<(), IdentityError> {
        let audit = NewAudit {
            project_id: None,
            actor: Actor::System,
            event_name: "auth.login.rejected",
            payload: serde_json::json!({"reason":reason}),
            occurred_at: now,
        };
        let mut conn = self.pool.acquire().await.map_err(IdentityError::new)?;
        append(&mut conn, &audit)
            .await
            .map_err(IdentityError::new)?;
        Ok(())
    }

    async fn create_session(&self, session: NewSession) -> Result<(), IdentityError> {
        let id = new_id();
        let mut tx = self.pool.begin().await.map_err(IdentityError::new)?;
        sqlx::query("INSERT INTO session(id,token_hash,member_id,pending_issuer,pending_subject,csrf_token,auth_time,created_at,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(id)
            .bind(session.token_hash)
            .bind(session.member_id.map(|id| id.as_uuid()))
            .bind(session.pending_issuer)
            .bind(session.pending_subject)
            .bind(session.csrf_token)
            .bind(session.auth_time)
            .bind(session.created_at)
            .bind(session.expires_at)
            .execute(&mut *tx)
            .await
            .map_err(IdentityError::new)?;
        let audit = NewAudit {
            project_id: None,
            actor: Actor::System,
            event_name: "auth.session.created",
            payload: serde_json::json!({"session_id":id.to_string()}),
            occurred_at: session.created_at,
        };
        append(&mut tx, &audit).await.map_err(IdentityError::new)?;
        tx.commit().await.map_err(IdentityError::new)
    }

    async fn revoke_session(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<bool, IdentityError> {
        let mut tx = self.pool.begin().await.map_err(IdentityError::new)?;
        let row = sqlx::query("UPDATE session SET revoked_at=$2 WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>$2 RETURNING member_id")
            .bind(token_hash)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(IdentityError::new)?;
        let Some(row) = row else {
            return Ok(false);
        };
        let member: Option<uuid::Uuid> = row.try_get("member_id").map_err(IdentityError::new)?;
        let actor = match member {
            Some(id) => {
                let id = MemberId::from_uuid(id);
                let role: String = sqlx::query_scalar("SELECT role::text FROM member WHERE id=$1")
                    .bind(id.as_uuid())
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(IdentityError::new)?;
                match member_role(&role) {
                    MemberRole::Owner => Actor::Owner(id),
                    MemberRole::Observer => Actor::Observer(id),
                }
            }
            None => Actor::System,
        };
        let audit = NewAudit {
            project_id: None,
            actor,
            event_name: "auth.session.revoked",
            payload: serde_json::json!({}),
            occurred_at: now,
        };
        append(&mut tx, &audit).await.map_err(IdentityError::new)?;
        tx.commit().await.map_err(IdentityError::new)?;
        Ok(true)
    }

    async fn claim_owner(
        &self,
        token_hash: &[u8],
        now: DateTime<Utc>,
    ) -> Result<ClaimOwner, IdentityError> {
        let mut tx = self.pool.begin().await.map_err(IdentityError::new)?;
        let row = sqlx::query("SELECT pending_issuer, pending_subject FROM session WHERE token_hash=$1 AND member_id IS NULL AND revoked_at IS NULL AND expires_at>$2 FOR UPDATE")
            .bind(token_hash)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(IdentityError::new)?;
        let Some(row) = row else {
            return Ok(ClaimOwner::NoPendingSession);
        };
        let issuer: String = row.try_get("pending_issuer").map_err(IdentityError::new)?;
        let subject: String = row.try_get("pending_subject").map_err(IdentityError::new)?;
        let id = new_id();
        let inserted = sqlx::query(
            "INSERT INTO member (id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,'owner')",
        )
        .bind(id)
        .bind(&issuer)
        .bind(&subject)
        .bind("Owner")
        .execute(&mut *tx)
        .await;
        if let Err(err) = inserted {
            return if err
                .as_database_error()
                .is_some_and(|e| e.is_unique_violation())
            {
                Ok(ClaimOwner::AlreadyClaimed)
            } else {
                Err(IdentityError::new(err))
            };
        }
        sqlx::query("UPDATE session SET member_id=$1 WHERE token_hash=$2")
            .bind(id)
            .bind(token_hash)
            .execute(&mut *tx)
            .await
            .map_err(IdentityError::new)?;
        let audit = NewAudit {
            project_id: None,
            actor: Actor::Owner(MemberId(id)),
            event_name: "auth.owner.claimed",
            payload: serde_json::json!({"member_id":id.to_string()}),
            occurred_at: now,
        };
        append(&mut tx, &audit).await.map_err(IdentityError::new)?;
        tx.commit().await.map_err(IdentityError::new)?;
        Ok(ClaimOwner::Claimed(MemberId(id)))
    }
}
