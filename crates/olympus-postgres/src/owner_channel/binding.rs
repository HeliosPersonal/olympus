//! PostgreSQL adapter of the Telegram binding.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use olympus_app::owner_channel::{BindingError, LiveBinding, Redeem, TelegramBinding};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::MemberId,
    owner_channel::{
        BindingId, BindingState, BindingView, ChannelState, LINK_CODE_TTL_SECS, RevokeSource,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use crate::{
    ids::new_id,
    storage::audit::{NewAudit, append},
};

const VIEW: &str = "SELECT id, state::text AS state, telegram_user_id, telegram_name, created_at, confirmed_at, revoked_at FROM telegram_binding";

/// Implements [`TelegramBinding`] on one pool.
pub struct PgTelegramBinding {
    pool: PgPool,
    clock: SharedClock,
}

impl PgTelegramBinding {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> BindingError {
    BindingError::Other(Box::new(error))
}

async fn audit(
    conn: &mut PgConnection,
    actor: Actor,
    event_name: &'static str,
    payload: Value,
    occurred_at: DateTime<Utc>,
) -> Result<(), BindingError> {
    let event = NewAudit {
        project_id: None,
        actor,
        event_name,
        payload,
        occurred_at,
    };
    append(conn, &event).await.map_err(other)?;
    Ok(())
}

fn state(value: &str) -> Result<BindingState, sqlx::Error> {
    match value {
        "pending" => Ok(BindingState::Pending),
        "active" => Ok(BindingState::Active),
        "revoked" => Ok(BindingState::Revoked),
        unknown => Err(sqlx::Error::Decode(
            format!("unknown binding state {unknown}").into(),
        )),
    }
}

fn view(row: &PgRow) -> Result<BindingView, sqlx::Error> {
    Ok(BindingView {
        id: BindingId(row.try_get("id")?),
        state: state(row.try_get("state")?)?,
        telegram_user_id: row.try_get("telegram_user_id")?,
        telegram_name: row.try_get("telegram_name")?,
        created_at: row.try_get("created_at")?,
        confirmed_at: row.try_get("confirmed_at")?,
        revoked_at: row.try_get("revoked_at")?,
    })
}

async fn view_by_id(conn: &mut PgConnection, id: BindingId) -> Result<BindingView, sqlx::Error> {
    let row = sqlx::query(&format!("{VIEW} WHERE id = $1"))
        .bind(id.0)
        .fetch_one(conn)
        .await?;
    view(&row)
}

#[async_trait]
impl TelegramBinding for PgTelegramBinding {
    async fn issue_code(
        &self,
        owner: MemberId,
        code_hash: [u8; 32],
    ) -> Result<DateTime<Utc>, BindingError> {
        let now = self.clock.now();
        let expires_at = now + Duration::seconds(LINK_CODE_TTL_SECS);
        let mut tx = self.pool.begin().await.map_err(other)?;
        // Serializes concurrent issues, so that one unused code is left.
        sqlx::query("SELECT id FROM member WHERE id = $1 FOR NO KEY UPDATE")
            .bind(owner.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        sqlx::query("UPDATE telegram_link_code SET superseded_at = $2 WHERE member_id = $1 AND used_at IS NULL AND superseded_at IS NULL")
            .bind(owner.as_uuid())
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        sqlx::query("INSERT INTO telegram_link_code (id, member_id, code_hash, created_at, expires_at) VALUES ($1, $2, $3, $4, $5)")
            .bind(new_id())
            .bind(owner.as_uuid())
            .bind(code_hash.as_slice())
            .bind(now)
            .bind(expires_at)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let payload = json!({ "expires_at": expires_at });
        audit(
            &mut tx,
            Actor::Owner(owner),
            "telegram.binding.code_issued",
            payload,
            now,
        )
        .await?;
        tx.commit().await.map_err(other)?;
        Ok(expires_at)
    }

    async fn redeem(&self, redeem: &Redeem) -> Result<bool, BindingError> {
        if redeem.telegram_user_id <= 0 || redeem.chat_id <= 0 {
            return Ok(false);
        }
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let code = sqlx::query("SELECT c.id, c.member_id FROM telegram_link_code c JOIN member m ON m.id = c.member_id WHERE c.code_hash = $1 AND c.used_at IS NULL AND c.superseded_at IS NULL AND c.expires_at > $2 AND m.status = 'active' AND m.role = 'owner' FOR UPDATE OF c")
            .bind(redeem.code_hash.as_slice())
            .bind(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?;
        let Some(code) = code else {
            return Ok(false);
        };
        let code_id: Uuid = code.try_get("id").map_err(other)?;
        let member_id: Uuid = code.try_get("member_id").map_err(other)?;
        let id = new_id();
        // The partial unique index refuses a second live binding, also under a race.
        let inserted = sqlx::query("INSERT INTO telegram_binding (id, member_id, telegram_user_id, chat_id, telegram_name, state, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, 'pending', $6, $6) ON CONFLICT ((true)) WHERE state IN ('pending','active') DO NOTHING")
            .bind(id)
            .bind(member_id)
            .bind(redeem.telegram_user_id)
            .bind(redeem.chat_id)
            .bind(&redeem.telegram_name)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        if inserted.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query("UPDATE telegram_link_code SET used_at = $2, binding_id = $3 WHERE id = $1")
            .bind(code_id)
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let payload = json!({
            "binding_id": id,
            "telegram_user_id": redeem.telegram_user_id,
            "update_id": redeem.update_id,
        });
        audit(
            &mut tx,
            Actor::Machine("owner-channel".to_owned()),
            "telegram.binding.requested",
            payload,
            now,
        )
        .await?;
        tx.commit().await.map_err(other)?;
        Ok(true)
    }

    async fn live_binding(
        &self,
        telegram_user_id: i64,
        chat_id: i64,
    ) -> Result<Option<LiveBinding>, BindingError> {
        let row = sqlx::query("SELECT b.id, b.member_id, b.state::text AS state, (m.status = 'active' AND m.role = 'owner') AS active_owner FROM telegram_binding b JOIN member m ON m.id = b.member_id WHERE b.telegram_user_id = $1 AND b.chat_id = $2 AND b.state IN ('pending','active')")
            .bind(telegram_user_id)
            .bind(chat_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        row.map(|row| {
            Ok(LiveBinding {
                id: BindingId(row.try_get("id")?),
                member_id: MemberId::from_uuid(row.try_get("member_id")?),
                state: state(row.try_get("state")?)?,
                member_is_active_owner: row.try_get("active_owner")?,
            })
        })
        .transpose()
        .map_err(|error: sqlx::Error| other(error))
    }

    async fn current(&self) -> Result<Option<BindingView>, BindingError> {
        sqlx::query(&format!(
            "{VIEW} ORDER BY revoked_at DESC NULLS FIRST LIMIT 1"
        ))
        .fetch_optional(&self.pool)
        .await
        .and_then(|row| row.as_ref().map(view).transpose())
        .map_err(other)
    }

    async fn channel_state(&self) -> Result<ChannelState, BindingError> {
        sqlx::query(
            "SELECT state, reason, updated_at FROM telegram_channel_state WHERE scope = 'telegram'",
        )
        .fetch_one(&self.pool)
        .await
        .and_then(|row| {
            Ok(ChannelState {
                state: row.try_get("state")?,
                reason: row.try_get("reason")?,
                updated_at: row.try_get("updated_at")?,
            })
        })
        .map_err(other)
    }

    async fn confirm(&self, owner: MemberId, id: BindingId) -> Result<BindingView, BindingError> {
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let current: Option<String> = sqlx::query_scalar(
            "SELECT state::text FROM telegram_binding WHERE id = $1 AND member_id = $2 FOR UPDATE",
        )
        .bind(id.0)
        .bind(owner.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(other)?;
        match current.as_deref() {
            None => return Err(BindingError::NotFound),
            Some("pending") => {}
            Some(_) => return Err(BindingError::NotPending),
        }
        sqlx::query("UPDATE telegram_binding SET state = 'active', confirmed_at = $2, updated_at = $2 WHERE id = $1")
            .bind(id.0)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let payload = json!({ "binding_id": id });
        audit(
            &mut tx,
            Actor::Owner(owner),
            "telegram.binding.confirmed",
            payload,
            now,
        )
        .await?;
        let confirmed = view_by_id(&mut tx, id).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(confirmed)
    }

    async fn revoke(
        &self,
        actor: &Actor,
        id: BindingId,
        source: RevokeSource,
    ) -> Result<BindingView, BindingError> {
        let (revoked_by, source_name, update_id) = match source {
            RevokeSource::Portal => (actor.as_history_string(), "portal", None),
            RevokeSource::Telegram { update_id } => {
                (format!("telegram:{update_id}"), "telegram", Some(update_id))
            }
        };
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let current: Option<String> =
            sqlx::query_scalar("SELECT state::text FROM telegram_binding WHERE id = $1 FOR UPDATE")
                .bind(id.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(other)?;
        match current.as_deref() {
            None => return Err(BindingError::NotFound),
            Some("revoked") => return Err(BindingError::AlreadyRevoked),
            Some(_) => {}
        }
        sqlx::query("UPDATE telegram_binding SET state = 'revoked', revoked_at = $2, revoked_by = $3, updated_at = $2 WHERE id = $1")
            .bind(id.0)
            .bind(now)
            .bind(revoked_by)
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        let payload = json!({ "binding_id": id, "source": source_name, "update_id": update_id });
        audit(
            &mut tx,
            actor.clone(),
            "telegram.binding.revoked",
            payload,
            now,
        )
        .await?;
        let revoked = view_by_id(&mut tx, id).await.map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(revoked)
    }
}
