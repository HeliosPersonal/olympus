//! Single-use action tokens. Only the SHA-256 of a token is stored.

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use olympus_app::owner_channel::{ActionTokens, NewAction, RedeemedAction, TokenError};
use olympus_domain::{
    clock::SharedClock,
    ids::MemberId,
    owner_channel::{BotActionKind, Target},
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use uuid::Uuid;

use crate::ids::new_id;

const TOKEN_CHARS: usize = 32;

/// Implements [`ActionTokens`] on one pool.
pub struct PgActionTokens {
    pool: PgPool,
    clock: SharedClock,
}

impl PgActionTokens {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> TokenError {
    TokenError::Other(Box::new(error))
}

/// `None` for a text that no token has.
fn hash(token: &str) -> Option<Vec<u8>> {
    let shaped = token.len() == TOKEN_CHARS
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    shaped.then(|| Sha256::digest(token.as_bytes()).to_vec())
}

/// `<status>@<updated_at in microseconds>` of the run or step.
async fn revision(conn: &mut PgConnection, target: Target) -> Result<Option<String>, TokenError> {
    let (sql, id) = match target {
        Target::Run(run) => (
            "SELECT status::text || '@' || (extract(epoch FROM updated_at) * 1000000)::bigint FROM olympus.run WHERE id = $1",
            run.as_uuid(),
        ),
        Target::Step(step) => (
            "SELECT status::text || '@' || (extract(epoch FROM updated_at) * 1000000)::bigint FROM olympus.step WHERE id = $1",
            step.as_uuid(),
        ),
    };
    sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(conn)
        .await
        .map_err(other)
}

fn action(row: &PgRow) -> Result<RedeemedAction, TokenError> {
    let name: String = row.try_get("action").map_err(other)?;
    Ok(RedeemedAction {
        id: row.try_get("id").map_err(other)?,
        action: BotActionKind::parse(&name).ok_or(TokenError::Unknown)?,
        target: serde_json::from_value(row.try_get("target").map_err(other)?).map_err(other)?,
        decision_key: row.try_get("decision_key").map_err(other)?,
    })
}

const SELECT: &str = "SELECT id, member_id, action::text AS action, target, decision_key, expected_revision, expires_at, used_at, result FROM olympus.bot_action WHERE token_hash = $1";

#[async_trait]
impl ActionTokens for PgActionTokens {
    async fn issue(&self, new: NewAction) -> Result<String, TokenError> {
        let mut tx = self.pool.begin().await.map_err(other)?;
        let expected = revision(&mut tx, new.target)
            .await?
            .ok_or(TokenError::Unknown)?;
        let token: String = sqlx::query_scalar("SELECT translate(encode(substring(uuid_send(gen_random_uuid()) || uuid_send(gen_random_uuid()) FROM 1 FOR 24), 'base64'), '+/', '-_')")
            .fetch_one(&mut *tx)
            .await
            .map_err(other)?;
        let now = self.clock.now();
        sqlx::query("INSERT INTO olympus.bot_action (id, token_hash, member_id, chat_id, decision_key, action, target, expected_revision, created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6::olympus.bot_action_kind, $7, $8, $9, $10)")
            .bind(new_id())
            .bind(hash(&token))
            .bind(new.member_id.as_uuid())
            .bind(new.chat_id)
            .bind(&new.decision_key)
            .bind(new.action.as_str())
            .bind(serde_json::to_value(new.target).map_err(other)?)
            .bind(expected)
            .bind(now)
            .bind(now + Duration::seconds(new.ttl_secs))
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        tx.commit().await.map_err(other)?;
        Ok(token)
    }

    async fn peek(
        &self,
        token: &str,
        member: MemberId,
    ) -> Result<Option<RedeemedAction>, TokenError> {
        let Some(hash) = hash(token) else {
            return Ok(None);
        };
        let row = sqlx::query(SELECT)
            .bind(hash)
            .fetch_optional(&self.pool)
            .await
            .map_err(other)?;
        match row {
            Some(row)
                if row.try_get::<Uuid, _>("member_id").map_err(other)? == member.as_uuid() =>
            {
                action(&row).map(Some)
            }
            _ => Ok(None),
        }
    }

    async fn redeem(
        &self,
        token: &str,
        update_id: i64,
        member: MemberId,
    ) -> Result<RedeemedAction, TokenError> {
        let hash = hash(token).ok_or(TokenError::Unknown)?;
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(other)?;
        let row = sqlx::query(&format!("{SELECT} FOR UPDATE"))
            .bind(hash)
            .fetch_optional(&mut *tx)
            .await
            .map_err(other)?
            .ok_or(TokenError::Unknown)?;
        if row.try_get::<Uuid, _>("member_id").map_err(other)? != member.as_uuid() {
            return Err(TokenError::Unknown);
        }
        if row
            .try_get::<DateTime<Utc>, _>("expires_at")
            .map_err(other)?
            <= now
        {
            return Err(TokenError::Expired);
        }
        let used: Option<DateTime<Utc>> = row.try_get("used_at").map_err(other)?;
        if let Some(at) = used {
            let result = row.try_get("result").map_err(other)?;
            return Err(TokenError::Used { at, result });
        }
        let found = action(&row)?;
        let expected: String = row.try_get("expected_revision").map_err(other)?;
        let current = revision(&mut tx, found.target).await?.unwrap_or_default();
        let stale = current != expected;
        let consumed = sqlx::query("UPDATE olympus.bot_action SET used_at = $2, used_by_update = $3, result = $4 WHERE id = $1 AND used_at IS NULL")
            .bind(found.id)
            .bind(now)
            .bind(update_id)
            .bind(stale.then_some("stale"))
            .execute(&mut *tx)
            .await
            .map_err(other)?;
        if consumed.rows_affected() == 0 {
            return Err(TokenError::Used {
                at: now,
                result: None,
            });
        }
        tx.commit().await.map_err(other)?;
        if stale {
            return Err(TokenError::Stale { current });
        }
        Ok(found)
    }

    async fn finish(&self, id: Uuid, result: &'static str) -> Result<(), TokenError> {
        sqlx::query("UPDATE olympus.bot_action SET result = $2 WHERE id = $1")
            .bind(id)
            .bind(result)
            .execute(&self.pool)
            .await
            .map_err(other)?;
        Ok(())
    }
}
