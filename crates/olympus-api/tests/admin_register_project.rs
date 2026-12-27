//! AC-12 `olympus-admin register-project` (rust-core T12).

use std::process::{Command, Output};

use olympus_testkit::TestDb;
use serde_json::{Value, json};

const REGISTER: [&str; 5] = [
    "register-project",
    "--slug",
    "constant-learning",
    "--name",
    "Constant Learning",
];

fn admin(database_url: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-admin"));
    command.args(args).env_remove("OLYMPUS_DATABASE_URL");
    if let Some(url) = database_url {
        command.env("OLYMPUS_DATABASE_URL", url);
    }
    command.output().expect("run olympus-admin")
}

fn registered(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout.clone()).expect("utf-8 output");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    serde_json::from_str(stdout.trim()).expect("one JSON line")
}

async fn state(db: &TestDb) -> (i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM olympus.project), (SELECT count(*) FROM olympus.workflow_revision)")
        .fetch_one(&db.admin)
        .await
        .expect("count projects and revisions")
}

#[tokio::test]
async fn register_project_creates_once() {
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    let first = registered(&admin(Some(&url), &REGISTER));
    let (id, name, key, revision, publisher): (uuid::Uuid, String, String, i32, String) =
        sqlx::query_as("SELECT p.id, p.name, w.workflow_key, w.revision, w.published_by FROM olympus.project p JOIN olympus.workflow_revision w ON w.project_id=p.id WHERE p.slug='constant-learning'")
            .fetch_one(&db.admin)
            .await
            .expect("the registered project");
    assert_eq!(
        first,
        json!({"event":"project_registered","project_id":id.to_string(),"slug":"constant-learning","created":true})
    );
    assert_eq!(
        (name.as_str(), key.as_str(), revision, publisher.as_str()),
        ("Constant Learning", "default", 1, "machine:olympus-admin")
    );

    let mut again = REGISTER;
    again[4] = "Another name";
    let second = registered(&admin(Some(&url), &again));
    assert_eq!(
        second,
        json!({"event":"project_registered","project_id":id.to_string(),"slug":"constant-learning","created":false})
    );
    assert_eq!(state(&db).await, (1, 1));
    let name: String = sqlx::query_scalar("SELECT name FROM olympus.project")
        .fetch_one(&db.admin)
        .await
        .expect("the project name");
    assert_eq!(name, "Constant Learning");
}

#[tokio::test]
async fn register_project_rejects_bad_input() {
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    let long_name = "n".repeat(201);
    let long_slug = "s".repeat(64);
    let usage_errors: [&[&str]; 10] = [
        &["register-project"],
        &["register-project", "--slug", "constant-learning"],
        &["register-project", "--name", "Constant Learning"],
        &["register-project", "--slug", "constant-learning", "--name"],
        &["register-project", "--slug", "a", "--name", "A", "extra"],
        &["register-project", "--slug", "a", "--title", "A"],
        &["register-project", "--slug", "Bad Slug", "--name", "A"],
        &["register-project", "--slug", &long_slug, "--name", "A"],
        &["register-project", "--slug", "a", "--name", "   "],
        &["register-project", "--slug", "a", "--name", &long_name],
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
    let usage = String::from_utf8_lossy(&admin(None, &[]).stderr).into_owned();
    assert!(
        usage.contains("set-job-cap") && usage.contains("register-project"),
        "{usage}"
    );
    let output = admin(None, &REGISTER);
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing_config"));
    assert!(!output.stderr.is_empty(), "{output:?}");
    assert_eq!(state(&db).await, (0, 0));
}
