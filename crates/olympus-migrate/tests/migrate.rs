//! Acceptance tests for the migrator role and the skip-gate guard (AC-13, T13).

mod common;
#[path = "common/migrations.rs"]
mod migrations;

use common::{DEADLINE, last_event, now, run_migrate, write_latest};
use migrations::migration_versions;
use olympus_testkit::TestDb;

#[tokio::test]
async fn migrate_up_applies_with_migrator_role() {
    let db = TestDb::upgraded_from(0).await;
    let backup = tempfile::tempdir().expect("backup root");
    write_latest(
        backup.path(),
        now() - chrono::Duration::hours(1),
        Some(now()),
        Some("0123456789abcdef"),
    );
    let run = run_migrate(
        &["up"],
        &[
            (
                "OLYMPUS_MIGRATOR_DATABASE_URL",
                db.url_for("olympus_migrator", &db.name),
            ),
            ("OLYMPUS_BACKUP_ROOT", backup.path().display().to_string()),
        ],
        &["OLYMPUS_ENV"],
        DEADLINE,
    );
    assert_eq!(
        run.status,
        Some(0),
        "olympus-migrate up exits 0; stderr: {}",
        run.stderr
    );
    let event = last_event(&run.stdout);
    assert_eq!(event["event"], "migrated", "{event}");
    assert!(
        event["applied"].as_u64().unwrap_or(0) > 0,
        "migrations are applied: {event}"
    );
    assert_eq!(
        event["last_version"].as_i64(),
        migration_versions().last().copied(),
        "{event}"
    );

    let owners: Vec<(String, String)> = sqlx::query_as(
        "SELECT tablename::text, tableowner::text FROM pg_tables WHERE schemaname = 'olympus'",
    )
    .fetch_all(&db.admin)
    .await
    .expect("list tables in schema olympus");
    assert!(
        !owners.is_empty(),
        "the migrations create tables in schema olympus"
    );
    for (table, owner) in &owners {
        assert_eq!(
            owner, "olympus_migrator",
            "table {table} is owned by the migrator role"
        );
    }
}

#[test]
fn skip_gate_refused_outside_development() {
    let url = "postgres://olympus_migrator@127.0.0.1:1/unused".to_owned();

    let unset = run_migrate(
        &["up", "--skip-backup-gate"],
        &[("OLYMPUS_MIGRATOR_DATABASE_URL", url.clone())],
        &["OLYMPUS_ENV", "OLYMPUS_BACKUP_ROOT"],
        DEADLINE,
    );
    assert_eq!(
        unset.status,
        Some(2),
        "--skip-backup-gate without OLYMPUS_ENV=development is a config error: {}",
        unset.stderr
    );

    let production = run_migrate(
        &["up", "--skip-backup-gate"],
        &[
            ("OLYMPUS_MIGRATOR_DATABASE_URL", url),
            ("OLYMPUS_ENV", "production".to_owned()),
        ],
        &["OLYMPUS_BACKUP_ROOT"],
        DEADLINE,
    );
    assert_eq!(
        production.status,
        Some(2),
        "--skip-backup-gate with OLYMPUS_ENV=production is refused: {}",
        production.stderr
    );
}
