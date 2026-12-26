//! constant-learning-poc T8, AC-08: the observation rows, samples, findings and incident tasks in PostgreSQL.

#[path = "release_observation/finding.rs"]
mod finding;
#[path = "release_observation/incident.rs"]
mod incident;
#[path = "release_observation/ingest.rs"]
mod ingest;
#[path = "release_observation/start.rs"]
mod start;
#[path = "release_observation/support.rs"]
mod support;

use olympus_postgres::storage::schema::{APPEND_ONLY_TABLES, MUTABLE_TABLES};
use olympus_testkit::TestDb;

#[tokio::test]
async fn observation_tables_are_migrated_and_classified() {
    let db = TestDb::fresh().await;
    let migrated: Option<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE version = 3600")
            .fetch_optional(&db.migrator)
            .await
            .expect("read the migrations");
    assert_eq!(
        migrated,
        Some(3600),
        "migration 3600_release_observation.sql is not applied"
    );
    assert!(APPEND_ONLY_TABLES.contains(&"release_signal_sample"));
    assert!(MUTABLE_TABLES.contains(&"release_observation"));
    assert!(MUTABLE_TABLES.contains(&"release_incident"));
}
