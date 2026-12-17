use olympus_core::testing::TestDb;
use sqlx::Row;

#[tokio::test]
async fn fresh_database_applies_migrations_in_order() {
    let db = TestDb::fresh().await;
    let mut expected: Vec<i64> =
        std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".sql"))
            .map(|name| name.split('_').next().unwrap().parse().unwrap())
            .collect();
    expected.sort_unstable();
    let actual: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&db.migrator)
            .await
            .unwrap();
    println!("migration order: {actual:?}");
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn app_role_has_no_memberships() {
    let db = TestDb::fresh().await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_auth_members m JOIN pg_roles r ON r.oid = m.member WHERE r.rolname IN ('olympus_app', 'olympus_backup')")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn role_limits_are_configured() {
    let db = TestDb::fresh().await;
    let row =
        sqlx::query("SELECT rolconnlimit, rolconfig FROM pg_roles WHERE rolname = 'olympus_app'")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(row.get::<i32, _>("rolconnlimit"), 20);
    let config: Vec<String> = row.get("rolconfig");
    for value in [
        "statement_timeout=15s",
        "lock_timeout=3s",
        "idle_in_transaction_session_timeout=30s",
    ] {
        assert!(
            config.iter().any(|entry| entry == value),
            "missing {value}: {config:?}"
        );
    }
    let timeout: String = sqlx::query_scalar("SHOW statement_timeout")
        .fetch_one(&db.app)
        .await
        .unwrap();
    assert_eq!(timeout, "15s");
}

#[tokio::test]
async fn runtime_role_cannot_run_ddl() {
    let db = TestDb::fresh().await;
    for statement in [
        "CREATE TABLE olympus.x(a int)",
        "ALTER TABLE olympus._sqlx_migrations ADD COLUMN x int",
        "DROP TABLE olympus._sqlx_migrations",
        "CREATE SCHEMA s",
        "TRUNCATE olympus._sqlx_migrations",
        "CREATE FUNCTION olympus.x() RETURNS int LANGUAGE sql AS 'SELECT 1'",
    ] {
        let error = sqlx::query(statement).execute(&db.app).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{statement}: {error}"
        );
    }
}

#[tokio::test]
async fn execution_tables_carry_project_id() {
    use olympus_core::storage::schema::{APPEND_ONLY_TABLES, MUTABLE_TABLES};
    let db = TestDb::fresh().await;
    for table in MUTABLE_TABLES.iter().chain(APPEND_ONLY_TABLES) {
        if ["project", "audit_checkpoint", "audit_event"].contains(table) {
            continue;
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND table_name = $1 AND column_name = 'project_id' AND data_type = 'uuid' AND is_nullable = 'NO'")
            .bind(table).fetch_one(&db.admin).await.unwrap();
        assert_eq!(count, 1, "{table}");
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM information_schema.columns WHERE table_schema = 'olympus' AND column_name LIKE '%workspace%'")
        .fetch_one(&db.admin).await.unwrap();
    assert_eq!(count, 0);
}
