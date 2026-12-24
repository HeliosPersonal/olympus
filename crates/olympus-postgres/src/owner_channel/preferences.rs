//! The owner's bot preferences. PostgreSQL knows the time zones.

use async_trait::async_trait;
use olympus_app::owner_channel::{OwnerPreferences, PrefError};
use olympus_domain::{
    clock::SharedClock,
    ids::MemberId,
    owner_channel::{Locale, Preferences},
};
use sqlx::{PgConnection, PgPool, Row};

/// Implements [`OwnerPreferences`] on one pool.
pub struct PgOwnerPreferences {
    pool: PgPool,
    clock: SharedClock,
}

impl PgOwnerPreferences {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn other<E: std::error::Error + Send + Sync + 'static>(error: E) -> PrefError {
    PrefError::Other(Box::new(error))
}

/// The stored preferences of a member, else the defaults.
pub(crate) async fn load(
    conn: &mut PgConnection,
    member: MemberId,
) -> Result<Preferences, sqlx::Error> {
    let row = sqlx::query("SELECT locale, timezone, quiet_start, quiet_end, digest_time FROM olympus.owner_preference WHERE member_id = $1")
        .bind(member.as_uuid())
        .fetch_optional(conn)
        .await?;
    let Some(row) = row else {
        return Ok(Preferences::default());
    };
    Ok(Preferences {
        locale: match row.try_get::<String, _>("locale")?.as_str() {
            "uk" => Locale::Uk,
            _ => Locale::En,
        },
        timezone: row.try_get("timezone")?,
        quiet_start: row.try_get("quiet_start")?,
        quiet_end: row.try_get("quiet_end")?,
        digest_time: row.try_get("digest_time")?,
    })
}

#[async_trait]
impl OwnerPreferences for PgOwnerPreferences {
    async fn get(&self, member: MemberId) -> Result<Preferences, PrefError> {
        let mut conn = self.pool.acquire().await.map_err(other)?;
        load(&mut conn, member).await.map_err(other)
    }

    async fn save(&self, member: MemberId, p: &Preferences) -> Result<(), PrefError> {
        let known: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
                .bind(&p.timezone)
                .fetch_one(&self.pool)
                .await
                .map_err(other)?;
        if !known {
            return Err(PrefError::InvalidTimezone);
        }
        let locale = match p.locale {
            Locale::En => "en",
            Locale::Uk => "uk",
        };
        sqlx::query("INSERT INTO olympus.owner_preference (member_id, locale, timezone, quiet_start, quiet_end, digest_time, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (member_id) DO UPDATE SET locale = excluded.locale, timezone = excluded.timezone, quiet_start = excluded.quiet_start, quiet_end = excluded.quiet_end, digest_time = excluded.digest_time, updated_at = excluded.updated_at")
            .bind(member.as_uuid())
            .bind(locale)
            .bind(&p.timezone)
            .bind(p.quiet_start)
            .bind(p.quiet_end)
            .bind(p.digest_time)
            .bind(self.clock.now())
            .execute(&self.pool)
            .await
            .map_err(other)?;
        Ok(())
    }
}
