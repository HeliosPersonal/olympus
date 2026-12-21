use olympus_core::ids::MemberId;
use sqlx::PgPool;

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
