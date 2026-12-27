//! AC-11 `olympus-admin set-job-cap` (rust-core T11).

use std::process::{Command, Output};

use olympus_testkit::TestDb;
use serde_json::{Value, json};

fn admin(database_url: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-admin"));
    command.args(args).env_remove("OLYMPUS_DATABASE_URL");
    if let Some(url) = database_url {
        command.env("OLYMPUS_DATABASE_URL", url);
    }
    command.output().expect("run olympus-admin")
}

async fn state(db: &TestDb) -> (i32, String, i64) {
    sqlx::query_as("SELECT max_active, updated_by, (SELECT count(*) FROM olympus.audit_event WHERE event_name='capacity.agent_jobs.changed') FROM olympus.capacity WHERE scope='agent_jobs'")
        .fetch_one(&db.admin)
        .await
        .expect("read the capacity state")
}

#[tokio::test]
async fn set_job_cap_sets_and_audits() {
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    let output = admin(Some(&url), &["set-job-cap", "6"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(
        line,
        json!({"event":"job_cap_set","previous":1000,"max_active":6})
    );
    assert_eq!(state(&db).await, (6, "machine:olympus-admin".into(), 1));
    let actor: String = sqlx::query_scalar(
        "SELECT actor FROM olympus.audit_event WHERE event_name='capacity.agent_jobs.changed'",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(actor, "machine:olympus-admin");
}

#[tokio::test]
async fn set_job_cap_rejects_bad_input() {
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    let usage_errors: [&[&str]; 7] = [
        &[],
        &["set-job-cap"],
        &["set-job-cap", "abc"],
        &["set-job-cap", "1001"],
        &["set-job-cap", "-1"],
        &["set-job-cap", "6", "7"],
        &["set-cap", "6"],
    ];
    for args in usage_errors {
        // Without a database URL too: usage is checked before any connection.
        for database_url in [Some(url.as_str()), None] {
            let output = admin(database_url, args);
            assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
            assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
            assert!(!output.stderr.is_empty(), "{args:?}: {output:?}");
        }
    }
    let output = admin(None, &["set-job-cap", "6"]);
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("OLYMPUS_DATABASE_URL"));
    assert!(!output.stderr.is_empty(), "{output:?}");
    assert_eq!(state(&db).await, (1000, "migration".into(), 0));
}
