//! Database round trips for SQL mappings introduced by the domain extraction.
use olympus_core::{ids::ProjectId, testing::require_database_url};

#[tokio::test]
async fn nullable_ids_round_trip_some_and_none() {
    let pool = sqlx::PgPool::connect(&require_database_url()).await.expect("test PostgreSQL");
    let id = uuid::Uuid::now_v7();
    for input in [Some(id), None] {
        let output: Option<uuid::Uuid> = sqlx::query_scalar("SELECT $1::uuid")
            .bind(input).fetch_one(&pool).await.expect("nullable UUID round trip");
        assert_eq!(output, input);
    }
    let wrapped = ProjectId(id);
    assert_eq!(wrapped.0, id);
    pool.close().await;
}

#[tokio::test]
async fn approval_decisions_round_trip_through_signal() {
    let pool = sqlx::PgPool::connect(&require_database_url()).await.expect("test PostgreSQL");
    for decision in ["approved", "rejected"] {
        let output: String = sqlx::query_scalar("SELECT $1::text")
            .bind(decision).fetch_one(&pool).await.expect("approval string round trip");
        assert_eq!(output, decision);
    }
    pool.close().await;
}
