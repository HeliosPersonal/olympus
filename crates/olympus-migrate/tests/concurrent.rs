//! Acceptance tests for the migration advisory lock (AC-13, T13).
//!
//! Two `olympus-migrate up` processes race on one database; the lock makes the migrations apply once.

mod common;
#[path = "common/migrations.rs"]
mod migrations;

use common::{DEADLINE, last_event, now, run_migrate, write_latest};
use migrations::migration_versions;
use olympus_testkit::TestDb;
use tokio::task::JoinSet;

const LOCK_KEY: &str = "0x4f4c594e";

#[tokio::test]
async fn concurrent_migrations_apply_once() {
    let db = TestDb::upgraded_from(0).await;
    let backup = tempfile::tempdir().expect("backup root");
    write_latest(
        backup.path(),
        now() - chrono::Duration::hours(1),
        Some(now()),
        Some("abc123"),
    );
    let url = db.url_for("olympus_migrator", &db.name);
    let root = backup.path().display().to_string();

    let mut jobs = JoinSet::new();
    for _ in 0..2 {
        let (url, root) = (url.clone(), root.clone());
        jobs.spawn_blocking(move || {
            run_migrate(
                &["up"],
                &[
                    ("OLYMPUS_MIGRATOR_DATABASE_URL", url.clone()),
                    ("OLYMPUS_BACKUP_ROOT", root.clone()),
                ],
                &["OLYMPUS_ENV"],
                DEADLINE,
            )
        });
    }
    let mut runs = Vec::new();
    let finished = tokio::time::timeout(DEADLINE * 2, async {
        while let Some(done) = jobs.join_next().await {
            runs.push(done.expect("migration process task"));
        }
    })
    .await;
    assert!(
        finished.is_ok(),
        "both migration Jobs finish before the deadline"
    );
    assert_eq!(runs.len(), 2);

    let mut applied = Vec::new();
    for run in &runs {
        assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
        let event = last_event(&run.stdout);
        assert_eq!(event["event"], "migrated", "{event}");
        applied.push(event["applied"].as_u64().expect("applied is a count"));
    }
    applied.sort_unstable();
    assert_eq!(applied[0], 0, "one Job applies nothing: {applied:?}");
    assert!(
        applied[1] > 0,
        "the other Job applies the migrations: {applied:?}"
    );
    let versions = migration_versions();
    assert_eq!(
        applied.iter().sum::<u64>(),
        versions.len() as u64,
        "together the Jobs apply each migration file once",
    );

    let recorded: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&db.migrator)
            .await
            .expect("read _sqlx_migrations");
    assert_eq!(recorded, versions, "one row per migration file");
}

#[tokio::test]
async fn lock_timeout_exits_4() {
    let db = TestDb::upgraded_from(0).await;
    let backup = tempfile::tempdir().expect("backup root");
    write_latest(
        backup.path(),
        now() - chrono::Duration::hours(1),
        Some(now()),
        Some("abc123"),
    );

    let mut holder = db.migrator.acquire().await.expect("holder connection");
    let held: bool = sqlx::query_scalar(&format!("SELECT pg_try_advisory_lock({LOCK_KEY})"))
        .fetch_one(&mut *holder)
        .await
        .expect("take the migration lock");
    assert!(held, "the test session holds the migration lock");

    let url = db.url_for("olympus_migrator", &db.name);
    let root = backup.path().display().to_string();
    let run = tokio::time::timeout(
        DEADLINE,
        tokio::task::spawn_blocking(move || {
            run_migrate(
                &["up"],
                &[
                    ("OLYMPUS_MIGRATOR_DATABASE_URL", url),
                    ("OLYMPUS_BACKUP_ROOT", root),
                    ("OLYMPUS_MIGRATE_LOCK_TIMEOUT_SECS", "1".to_owned()),
                ],
                &["OLYMPUS_ENV"],
                DEADLINE,
            )
        }),
    )
    .await
    .expect("the lock wait ends before the deadline")
    .expect("migration process task");
    assert_eq!(
        run.status,
        Some(4),
        "a lock timeout exits 4; stdout: {} stderr: {}",
        run.stdout,
        run.stderr
    );

    let released: bool = sqlx::query_scalar(&format!("SELECT pg_advisory_unlock({LOCK_KEY})"))
        .fetch_one(&mut *holder)
        .await
        .expect("release the migration lock");
    assert!(released);
}
