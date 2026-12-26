//! Acceptance tests for the migrator role, the skip-gate guard, the backup refusal and the
//! `lint` subcommand (AC-13, T13).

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

#[tokio::test]
async fn up_refuses_missing_or_stale_backup_before_migrating() {
    let db = TestDb::upgraded_from(0).await;
    // Model a database where no migration has run: the migrations table does not exist yet.
    sqlx::query("DROP TABLE IF EXISTS _sqlx_migrations")
        .execute(&db.migrator)
        .await
        .expect("start from a database without migrations");

    let missing = tempfile::tempdir().expect("backup root");
    let stale = tempfile::tempdir().expect("backup root");
    write_latest(
        stale.path(),
        now() - chrono::Duration::minutes(24 * 60 + 1),
        Some(now()),
        Some("abc123"),
    );
    for (root, reason) in [(missing.path(), "missing"), (stale.path(), "stale")] {
        let run = run_migrate(
            &["up"],
            &[
                (
                    "OLYMPUS_MIGRATOR_DATABASE_URL",
                    db.url_for("olympus_migrator", &db.name),
                ),
                ("OLYMPUS_BACKUP_ROOT", root.display().to_string()),
            ],
            &["OLYMPUS_ENV"],
            DEADLINE,
        );
        assert_eq!(
            run.status,
            Some(3),
            "a {reason} backup exits 3; stderr: {}",
            run.stderr
        );
        let event = last_event(&run.stdout);
        assert_eq!(event["event"], "backup_gate_failed", "{event}");
        assert_eq!(event["reason"], reason, "{event}");

        let table: Option<String> =
            sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations')::text")
                .fetch_one(&db.admin)
                .await
                .expect("look up the migrations table");
        assert_eq!(
            table, None,
            "a {reason} backup leaves no _sqlx_migrations table"
        );
    }
}

#[test]
fn lint_subcommand_exit_codes() {
    let none: Vec<(&str, String)> = Vec::new();
    let dir = tempfile::tempdir().expect("migrations directory");
    std::fs::write(
        dir.path().join("9999_add_note.sql"),
        "ALTER TABLE olympus.step ADD COLUMN note text;\n",
    )
    .expect("write an additive migration");
    let clean = run_migrate(
        &[
            "lint",
            "--above",
            "0",
            "--dir",
            &dir.path().display().to_string(),
        ],
        &none,
        &[],
        DEADLINE,
    );
    assert_eq!(
        clean.status,
        Some(0),
        "no violations exit 0; stderr: {}",
        clean.stderr
    );
    assert!(
        clean.stdout.trim().is_empty(),
        "no violations print no lines: {}",
        clean.stdout
    );

    let breaking = tempfile::tempdir().expect("migrations directory");
    std::fs::write(
        breaking.path().join("9999_drop.sql"),
        "ALTER TABLE olympus.step DROP COLUMN max_attempts;\n",
    )
    .expect("write a breaking migration");
    let dir_arg = breaking.path().display().to_string();
    let found = run_migrate(
        &["lint", "--above", "0", "--dir", &dir_arg],
        &none,
        &[],
        DEADLINE,
    );
    assert_eq!(
        found.status,
        Some(1),
        "a violation exits 1; stderr: {}",
        found.stderr
    );
    let line: serde_json::Value = serde_json::from_str(found.stdout.trim())
        .unwrap_or_else(|e| panic!("violation line is JSON: {e}: {}", found.stdout));
    assert_eq!(line["file"], "9999_drop.sql", "{line}");
    assert_eq!(line["rule"], "drop-column", "{line}");
    assert_eq!(line["line"], 1, "{line}");

    let above = run_migrate(
        &["lint", "--above", "9999", "--dir", &dir_arg],
        &none,
        &[],
        DEADLINE,
    );
    assert_eq!(
        above.status,
        Some(0),
        "only files above the version are linted: {}",
        above.stdout
    );

    let usage = run_migrate(&["lint", "--dir", &dir_arg], &none, &[], DEADLINE);
    assert_eq!(
        usage.status,
        Some(2),
        "lint without --above is a usage error"
    );
}
