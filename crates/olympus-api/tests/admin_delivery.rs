//! AC-08 `olympus-admin publish-agent-workflow` and `set-repository` (agent-delivery T8).

use std::process::{Child, Command, Output, Stdio};

use olympus_domain::{domain::actor::Actor, ids::ProjectId, workflow::graph::WorkflowGraph};
use olympus_platform::clock::SystemClock;
use olympus_postgres::workflow::revisions::publish_revision;
use olympus_testkit::TestDb;
use serde_json::{Value, json};

const SLUG: &str = "constant-learning";
const PUBLISH: [&str; 3] = ["publish-agent-workflow", "--slug", SLUG];
const SET: [&str; 5] = ["set-repository", "--slug", SLUG, "--repo", "acme/widgets"];

fn command(database_url: Option<&str>, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_olympus-admin"));
    command.args(args).env_remove("OLYMPUS_DATABASE_URL");
    // The application role has few connections, and some tests run several processes.
    command.env("OLYMPUS_DB_POOL_MAX", "2");
    if let Some(url) = database_url {
        command.env("OLYMPUS_DATABASE_URL", url);
    }
    command
}

fn admin(database_url: Option<&str>, args: &[&str]) -> Output {
    command(database_url, args)
        .output()
        .expect("run olympus-admin")
}

fn printed(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout.clone()).expect("utf-8 output");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    serde_json::from_str(stdout.trim()).expect("one JSON line")
}

/// A database with one registered project, its application URL and the project id.
async fn project() -> (TestDb, String, uuid::Uuid) {
    let db = TestDb::fresh().await;
    let url = db.url_for("olympus_app", &db.name);
    printed(&admin(
        Some(&url),
        &[
            "register-project",
            "--slug",
            SLUG,
            "--name",
            "Constant Learning",
        ],
    ));
    let id = sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug=$1")
        .bind(SLUG)
        .fetch_one(&db.admin)
        .await
        .expect("the project");
    (db, url, id)
}

async fn revisions(db: &TestDb) -> Vec<(i32, Value)> {
    sqlx::query_as("SELECT revision,graph FROM olympus.workflow_revision WHERE workflow_key='default' ORDER BY revision")
        .fetch_all(&db.admin)
        .await
        .expect("read the revisions")
}

async fn repositories(db: &TestDb) -> Vec<(uuid::Uuid, String, String)> {
    sqlx::query_as("SELECT project_id,repository,ci_workflow FROM olympus.project_repository")
        .fetch_all(&db.admin)
        .await
        .expect("read the repositories")
}

fn published(project: uuid::Uuid, revision: i32, created: bool) -> Value {
    json!({"event":"workflow_published","project_id":project.to_string(),"workflow_key":"default","revision":revision,"created":created})
}

#[tokio::test]
async fn publish_is_idempotent() {
    let (db, url, id) = project().await;
    let first_revision = revisions(&db).await;

    assert_eq!(
        printed(&admin(Some(&url), &PUBLISH)),
        published(id, 2, true)
    );
    assert_eq!(
        printed(&admin(Some(&url), &PUBLISH)),
        published(id, 2, false)
    );

    let after = revisions(&db).await;
    assert_eq!(after.len(), 2);
    assert_eq!(after[0], first_revision[0]);
    let graph = &after[1].1;
    let keys: Vec<&str> = graph["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|node| node["key"].as_str().expect("a key"))
        .collect();
    assert_eq!(
        keys,
        [
            "context",
            "analysis",
            "developer",
            "qa",
            "join_dev_qa",
            "paired_verify",
            "oracle_review",
            "gate_implementation",
            "gate_tests",
            "ci",
            "ci_gate",
            "merge",
            "candidate",
            "approval",
            "deploy",
        ]
    );

    // Only the newest revision is compared: a later one makes it publish again.
    publish_revision(
        &db.app,
        &SystemClock,
        ProjectId::from_uuid(id),
        "default",
        &WorkflowGraph::default_graph(),
        &Actor::System,
    )
    .await
    .expect("publish another graph");
    assert_eq!(
        printed(&admin(Some(&url), &PUBLISH)),
        published(id, 4, true)
    );
    assert_eq!(revisions(&db).await[3].1, *graph);
    let publisher: String =
        sqlx::query_scalar("SELECT published_by FROM olympus.workflow_revision WHERE revision=4")
            .fetch_one(&db.admin)
            .await
            .expect("the publisher");
    assert_eq!(publisher, "machine:olympus-admin");
}

#[tokio::test]
async fn concurrent_publishes_add_one_revision() {
    let (db, url, id) = project().await;

    let children: Vec<Child> = (0..6)
        .map(|_| {
            command(Some(&url), &PUBLISH)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("start olympus-admin")
        })
        .collect();
    let lines: Vec<Value> = children
        .into_iter()
        .map(|child| printed(&child.wait_with_output().expect("wait for olympus-admin")))
        .collect();

    let created = lines.iter().filter(|line| line["created"] == true).count();
    assert_eq!(created, 1, "{lines:?}");
    for line in &lines {
        assert_eq!(
            *line,
            published(id, 2, line["created"] == true),
            "{lines:?}"
        );
    }
    assert_eq!(revisions(&db).await.len(), 2);
}

#[tokio::test]
async fn admin_commands() {
    let (db, url, id) = project().await;
    let set = |repository: &str, workflow: &str| json!({"event":"repository_set","project_id":id.to_string(),"repository":repository,"ci_workflow":workflow});

    assert_eq!(
        printed(&admin(Some(&url), &SET)),
        set("acme/widgets", "candidate-build.yml")
    );
    assert_eq!(
        repositories(&db).await,
        [(id, "acme/widgets".into(), "candidate-build.yml".into())]
    );

    let replaced = [
        "set-repository",
        "--slug",
        SLUG,
        "--repo",
        "acme/gadgets",
        "--ci-workflow",
        "ci.yaml",
    ];
    assert_eq!(
        printed(&admin(Some(&url), &replaced)),
        set("acme/gadgets", "ci.yaml")
    );
    let row = [(id, "acme/gadgets".to_owned(), "ci.yaml".to_owned())];
    assert_eq!(repositories(&db).await, row);

    let refused_values: [&[&str]; 8] = [
        &["publish-agent-workflow", "--slug", "nobody"],
        &[
            "set-repository",
            "--slug",
            "nobody",
            "--repo",
            "acme/widgets",
        ],
        &["set-repository", "--slug", SLUG, "--repo", "widgets"],
        &["set-repository", "--slug", SLUG, "--repo", "acme/widgets/x"],
        &["set-repository", "--slug", SLUG, "--repo", "acme/wid gets"],
        &[
            "set-repository",
            "--slug",
            SLUG,
            "--repo",
            "acme/widgets",
            "--ci-workflow",
            "ci.txt",
        ],
        &[
            "set-repository",
            "--slug",
            SLUG,
            "--repo",
            "acme/widgets",
            "--ci-workflow",
            "a/ci.yml",
        ],
        &[
            "set-repository",
            "--slug",
            SLUG,
            "--repo",
            "acme/widgets",
            "--ci-workflow",
            ".yml",
        ],
    ];
    for args in refused_values {
        let output = admin(Some(&url), args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        assert!(!output.stderr.is_empty(), "{args:?}: {output:?}");
    }

    let usage_errors: [&[&str]; 6] = [
        &["publish-agent-workflow"],
        &["publish-agent-workflow", "--slug"],
        &["publish-agent-workflow", "--slug", SLUG, "extra"],
        &["set-repository", "--slug", SLUG],
        &["set-repository", "--repo", "acme/widgets"],
        &[
            "set-repository",
            "--slug",
            SLUG,
            "--repo",
            "acme/widgets",
            "--ci-workflow",
        ],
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
    for args in [&PUBLISH[..], &SET[..]] {
        let output = admin(None, args);
        assert_eq!(output.status.code(), Some(78), "{args:?}: {output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("missing_config"));
    }
    assert_eq!(repositories(&db).await, row);
    assert_eq!(revisions(&db).await.len(), 1);
}
