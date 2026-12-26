//! `set-repository --agent-image`: what names the toolchain image of a project.

use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use olympus_testkit::TestDb;
use serde_json::{Value, json};

const SLUG: &str = "constant-learning";
const SET: [&str; 5] = ["set-repository", "--slug", SLUG, "--repo", "acme/widgets"];

fn admin(url: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_olympus-admin"))
        .args(args)
        .env("OLYMPUS_DATABASE_URL", url)
        .env("OLYMPUS_DB_POOL_MAX", "2")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start olympus-admin");
    let end = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("poll olympus-admin").is_none() {
        if Instant::now() >= end {
            child.kill().expect("kill olympus-admin");
            panic!("olympus-admin did not end: {args:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("the output")
}

async fn project() -> (TestDb, String) {
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    let registered = admin(
        &url,
        &[
            "register-project",
            "--slug",
            SLUG,
            "--name",
            "Constant Learning",
        ],
    );
    assert_eq!(registered.status.code(), Some(0), "{registered:?}");
    (db, url)
}

fn image() -> String {
    format!(
        "ghcr.io/heliospersonal/olympus-agent-dotnet@sha256:{}",
        "b".repeat(64)
    )
}

async fn stored(db: &TestDb) -> Vec<Option<String>> {
    sqlx::query_scalar("SELECT agent_image FROM olympus.project_repository")
        .fetch_all(&db.admin)
        .await
        .expect("read the repositories")
}

#[tokio::test]
async fn set_repository_stores_pinned_image() {
    let (db, url) = project().await;
    let image = image();
    let named: Vec<&str> = SET
        .iter()
        .copied()
        .chain(["--agent-image", &image])
        .collect();
    let output = admin(&url, &named);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stored(&db).await, [Some(image.clone())]);

    let payload: Value = sqlx::query_scalar(
        "SELECT payload FROM olympus.audit_event WHERE event_name = 'delivery.repository.set'",
    )
    .fetch_one(&db.admin)
    .await
    .expect("the audit event");
    assert_eq!(payload["agent_image"], json!(image));

    let output = admin(&url, &SET);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stored(&db).await, [None], "an absent flag clears the image");
}

#[tokio::test]
async fn unpinned_image_is_refused() {
    let (db, url) = project().await;
    let image = image();
    // The flag is known: a pinned image is accepted, then an unpinned one changes nothing.
    let named: Vec<&str> = SET
        .iter()
        .copied()
        .chain(["--agent-image", &image])
        .collect();
    let output = admin(&url, &named);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    for refused in ["ghcr.io/heliospersonal/olympus-agent-dotnet:latest", ""] {
        let args: Vec<&str> = SET
            .iter()
            .copied()
            .chain(["--agent-image", refused])
            .collect();
        let output = admin(&url, &args);
        assert_ne!(output.status.code(), Some(0), "{refused}: {output:?}");
        assert_eq!(stored(&db).await, [Some(image.clone())]);
    }
}
