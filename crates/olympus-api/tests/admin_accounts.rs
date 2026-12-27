//! AC-09 `olympus-admin` provider account and pricing commands (agent-delivery T9). Secret names
//! are made up: Olympus never reads a provider Secret.

use std::{
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::Arc,
};

use olympus_app::execution::{StepEngine, WorkQueue};
use olympus_domain::{
    agent_contract::AdapterFailure,
    agent_jobs::AttemptOutcome,
    domain::actor::Actor,
    ids::ProjectId,
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{graph::WorkflowGraph, step_result::StepReceipt},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgExecution,
    workflow::{
        revisions::publish_revision,
        start_run::{RequestKey, StartRunCommand, start_run},
    },
};
use olympus_testkit::{TestDb, fixtures};
use serde_json::{Value, json};
use tempfile::TempDir;

const SLUG: &str = "constant-learning";
const SECRET: &str = "olympus-provider-main";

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

/// The one JSON line of a successful command, which never names a Secret.
fn printed(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout.clone()).expect("utf-8 output");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    no_secret_name(output);
    serde_json::from_str(stdout.trim()).expect("one JSON line")
}

fn no_secret_name(output: &Output) {
    for stream in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains("olympus-provider-"), "{text}");
    }
}

/// Exit 2 with a message and no result line.
fn refused(database_url: Option<&str>, args: &[&str]) {
    let output = admin(database_url, args);
    assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    assert!(!output.stderr.is_empty(), "{args:?}: {output:?}");
    no_secret_name(&output);
}

/// A database with one registered project, its application URL and the project id.
async fn project() -> (TestDb, String, uuid::Uuid) {
    let db = TestDb::fresh().await;
    db.migrator.close().await;
    let url = db.url_for("olympus_app", &db.name);
    let output = admin(
        Some(&url),
        &[
            "register-project",
            "--slug",
            SLUG,
            "--name",
            "Constant Learning",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let id = sqlx::query_scalar("SELECT id FROM olympus.project WHERE slug=$1")
        .bind(SLUG)
        .fetch_one(&db.admin)
        .await
        .expect("the project");
    (db, url, id)
}

fn register<'a>(name: &'a str, secret_ref: &'a str) -> Vec<&'a str> {
    vec![
        "register-provider-account",
        "--slug",
        SLUG,
        "--name",
        name,
        "--secret-ref",
        secret_ref,
    ]
}

fn with_fee<'a>(name: &'a str, secret_ref: &'a str, fee: &'a str) -> Vec<&'a str> {
    let mut args = register(name, secret_ref);
    args.extend(["--monthly-fee-usd-micros", fee]);
    args
}

fn on_account<'a>(command: &'a str, slug: &'a str, name: &'a str) -> [&'a str; 5] {
    [command, "--slug", slug, "--name", name]
}

type Account = (
    uuid::Uuid,
    String,
    String,
    String,
    i32,
    String,
    String,
    Option<i64>,
);

async fn accounts(db: &TestDb) -> Vec<Account> {
    sqlx::query_as(
        "SELECT id,name,client,billing_mode,concurrency_limit,secret_ref,status,\
         monthly_fee_usd_micros FROM olympus.provider_account ORDER BY name",
    )
    .fetch_all(&db.admin)
    .await
    .expect("read the accounts")
}

async fn status(db: &TestDb, name: &str) -> String {
    sqlx::query_scalar("SELECT status FROM olympus.provider_account WHERE name=$1")
        .bind(name)
        .fetch_one(&db.admin)
        .await
        .expect("read the account")
}

/// `(actor, payload)` of an audit event, oldest first.
async fn audits(db: &TestDb, event: &str) -> Vec<(String, Value)> {
    sqlx::query_as("SELECT actor,payload FROM olympus.audit_event WHERE event_name=$1 ORDER BY seq")
        .bind(event)
        .fetch_all(&db.admin)
        .await
        .expect("read the audit events")
}

fn audited(payload: Value) -> (String, Value) {
    ("machine:olympus-admin".to_owned(), payload)
}

#[tokio::test]
async fn admin_register_account() {
    let (db, url, project_id) = project().await;
    let args = with_fee("main", SECRET, "30000000");

    let first = printed(&admin(Some(&url), &args));
    let id = first["account_id"]
        .as_str()
        .expect("an account id")
        .to_owned();
    let line = |created: bool| {
        json!({"event":"provider_account_registered","project_id":project_id.to_string(),
            "account_id":id,"name":"main","client":"claude_code","billing_mode":"subscription",
            "concurrency_limit":1,"created":created})
    };
    assert_eq!(first, line(true));
    assert_eq!(printed(&admin(Some(&url), &args)), line(false));

    let row: Account = (
        id.parse().expect("a uuid"),
        "main".into(),
        "claude_code".into(),
        "subscription".into(),
        1,
        SECRET.into(),
        "active".into(),
        Some(30_000_000),
    );
    assert_eq!(accounts(&db).await, std::slice::from_ref(&row));
    assert_eq!(
        audits(&db, "agent.account.registered").await,
        [audited(
            json!({"schema_version":1,"account_id":id,"name":"main"})
        )]
    );

    // The same name with other values, or a Secret in use.
    refused(Some(&url), &with_fee("main", SECRET, "1"));
    refused(Some(&url), &register("main", SECRET));
    refused(
        Some(&url),
        &with_fee("main", "olympus-provider-other", "30000000"),
    );
    refused(Some(&url), &register("second", SECRET));
    // Values that the table refuses.
    refused(Some(&url), &register("Bad Name", "olympus-provider-two"));
    refused(Some(&url), &register("two", "other-two"));
    refused(
        Some(&url),
        &with_fee("two", "olympus-provider-two", "1000000000001"),
    );
    refused(
        Some(&url),
        &[
            "register-provider-account",
            "--slug",
            "nobody",
            "--name",
            "two",
            "--secret-ref",
            "olympus-provider-two",
        ],
    );
    assert_eq!(accounts(&db).await, [row]);

    let usage_errors: [Vec<&str>; 6] = [
        vec!["register-provider-account", "--slug", SLUG, "--name", "two"],
        vec!["register-provider-account", "--slug", SLUG],
        with_fee("two", "olympus-provider-two", "-1"),
        with_fee("two", "olympus-provider-two", "ten"),
        {
            let mut args = register("two", "olympus-provider-two");
            args.extend(["--billing-mode", "api_key"]);
            args
        },
        {
            let mut args = register("two", "olympus-provider-two");
            args.extend(["--name", "three"]);
            args
        },
    ];
    for args in &usage_errors {
        // Without a database URL too: usage is checked before any connection.
        refused(Some(&url), args);
        refused(None, args);
    }
    let output = admin(None, &args);
    assert_eq!(output.status.code(), Some(78), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing_config"));
    no_secret_name(&output);
    assert_eq!(accounts(&db).await.len(), 1);

    // The fee is optional.
    let second = printed(&admin(
        Some(&url),
        &register("second", "olympus-provider-second"),
    ));
    assert_eq!(second["created"], true);
    assert_eq!(accounts(&db).await[1].7, None);
    assert_eq!(audits(&db, "agent.account.registered").await.len(), 2);
}

/// One run of the project whose only step is blocked on an expired login. `key` names its
/// task and request.
async fn expired_run(db: &TestDb, project: ProjectId, key: &str) -> (uuid::Uuid, uuid::Uuid) {
    let graph: WorkflowGraph = serde_json::from_value(json!({"schema_version":1,"edges":[],
        "nodes":[{"key":"root","kind":"agent","title":"root","role":null,"config":{}}]}))
    .expect("the graph deserializes");
    publish_revision(&db.app, &SystemClock, project, "w", &graph, &Actor::System)
        .await
        .expect("publish the graph");
    let task = fixtures::insert_task(db, project, key, "Task").await;
    let command = StartRunCommand {
        project_id: project,
        request_key: RequestKey::try_from(key).expect("a request key"),
        task_id: task.id,
        expected_task_revision: 1,
        workflow_key: "w".into(),
        expected_workflow_revision: None,
        source_revision: "a".repeat(40),
        role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}}))
            .expect("parse the role policy"),
        budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null}))
            .expect("parse the budget"),
        route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]}))
            .expect("parse the route"),
        actor: Actor::System,
    };
    let run = start_run(&db.app, &SystemClock, command)
        .await
        .expect("start the run")
        .run
        .id;
    let engine = PgExecution::new(db.app.clone(), Arc::new(SystemClock));
    let claim = engine
        .claim_next("t9-test", &ClaimConfig::default())
        .await
        .expect("claim")
        .expect("a ready step");
    let receipt = StepReceipt {
        claim: ClaimRef {
            step_id: claim.step_id,
            fencing_token: claim.fencing_token,
        },
        result: AttemptOutcome::Adapter(AdapterFailure::AuthExpired).step_result(),
        artifacts: vec![],
        detail: json!({}),
    };
    engine
        .commit_result(&Actor::Orchestrator("t9-test".into()), receipt)
        .await
        .expect("commit");
    (run.as_uuid(), claim.step_id.as_uuid())
}

async fn states(db: &TestDb, run: uuid::Uuid, step: uuid::Uuid) -> (String, String) {
    sqlx::query_as(
        "SELECT r.status::text,s.status::text FROM olympus.run r JOIN olympus.step s \
         ON s.run_id=r.id WHERE r.id=$1 AND s.id=$2",
    )
    .bind(run)
    .bind(step)
    .fetch_one(&db.admin)
    .await
    .expect("read the run")
}

async fn set_status(db: &TestDb, status: &str) {
    sqlx::query("UPDATE olympus.provider_account SET status=$1")
        .bind(status)
        .execute(&db.admin)
        .await
        .expect("set the status");
}

#[tokio::test]
async fn admin_reactivate() {
    let (db, url, project_id) = project().await;
    let registered = printed(&admin(Some(&url), &register("main", SECRET)));
    let id = registered["account_id"].clone();
    let (run, step) = expired_run(&db, ProjectId::from_uuid(project_id), "T-1").await;
    set_status(&db, "auth_expired").await;
    assert_eq!(
        states(&db, run, step).await,
        ("blocked".into(), "blocked".into())
    );

    let args = on_account("reactivate-provider-account", SLUG, "main");
    let line = |changed: bool, resumed: u32| {
        json!({"event":"provider_account_reactivated","account_id":id,"changed":changed,
            "runs_resumed":resumed})
    };
    assert_eq!(printed(&admin(Some(&url), &args)), line(true, 1));
    assert_eq!(status(&db, "main").await, "active");
    assert_eq!(
        states(&db, run, step).await,
        ("running".into(), "ready".into())
    );
    assert_eq!(printed(&admin(Some(&url), &args)), line(false, 0));
    let events = audits(&db, "agent.account.reactivated").await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "machine:olympus-admin");

    set_status(&db, "disabled").await;
    refused(Some(&url), &args);
    assert_eq!(status(&db, "main").await, "disabled");
    refused(
        Some(&url),
        &on_account("reactivate-provider-account", SLUG, "nobody"),
    );
    refused(
        Some(&url),
        &on_account("reactivate-provider-account", "nobody", "main"),
    );
    let usage: [&str; 3] = ["reactivate-provider-account", "--slug", SLUG];
    refused(Some(&url), &usage);
    refused(None, &usage);
    assert_eq!(audits(&db, "agent.account.reactivated").await.len(), 1);
}

#[tokio::test]
async fn admin_reactivate_reports_a_run_that_cannot_resume() {
    let (db, url, project_id) = project().await;
    let registered = printed(&admin(Some(&url), &register("main", SECRET)));
    let project = ProjectId::from_uuid(project_id);
    let mut runs = Vec::new();
    for key in ["T-1", "T-2", "T-3"] {
        runs.push(expired_run(&db, project, key).await);
    }
    set_status(&db, "auth_expired").await;
    // The database refuses every change of the oldest run.
    let (broken, broken_step) = runs[0];
    sqlx::query(
        "CREATE FUNCTION olympus.refuse_run() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'refused by the test'; END $$",
    )
    .execute(&db.admin)
    .await
    .expect("create the function");
    sqlx::query(&format!(
        "CREATE TRIGGER refuse_run BEFORE UPDATE ON olympus.run FOR EACH ROW \
         WHEN (OLD.id = '{broken}') EXECUTE FUNCTION olympus.refuse_run()"
    ))
    .execute(&db.admin)
    .await
    .expect("create the trigger");

    let args = on_account("reactivate-provider-account", SLUG, "main");
    let output = admin(Some(&url), &args);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    no_secret_name(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&broken.to_string()), "{stderr}");
    for (run, _) in &runs[1..] {
        assert!(!stderr.contains(&run.to_string()), "{stderr}");
    }
    assert_eq!(status(&db, "main").await, "active");
    assert_eq!(
        states(&db, broken, broken_step).await,
        ("blocked".into(), "blocked".into())
    );
    for &(run, step) in &runs[1..] {
        assert_eq!(
            states(&db, run, step).await,
            ("running".into(), "ready".into())
        );
    }

    // Once the cause is gone, the command resumes the run that was left.
    sqlx::query("DROP TRIGGER refuse_run ON olympus.run")
        .execute(&db.admin)
        .await
        .expect("drop the trigger");
    assert_eq!(
        printed(&admin(Some(&url), &args)),
        json!({"event":"provider_account_reactivated","account_id":registered["account_id"],
            "changed":false,"runs_resumed":1})
    );
    assert_eq!(
        states(&db, broken, broken_step).await,
        ("running".into(), "ready".into())
    );
}

#[tokio::test]
async fn admin_disable() {
    let (db, url, _) = project().await;
    let registered = printed(&admin(Some(&url), &register("main", SECRET)));
    let id = registered["account_id"].clone();
    let args = on_account("disable-provider-account", SLUG, "main");
    let line = |changed: bool| json!({"event":"provider_account_disabled","account_id":id,"changed":changed});
    assert_eq!(printed(&admin(Some(&url), &args)), line(true));
    assert_eq!(printed(&admin(Some(&url), &args)), line(false));
    assert_eq!(status(&db, "main").await, "disabled");
    let disabled = audited(json!({"schema_version":1,"account_id":id,"name":"main"}));
    assert_eq!(audits(&db, "agent.account.disabled").await, [disabled]);

    refused(
        Some(&url),
        &on_account("disable-provider-account", SLUG, "nobody"),
    );
    refused(
        Some(&url),
        &on_account("disable-provider-account", "nobody", "main"),
    );
    let usage: [&str; 3] = ["disable-provider-account", "--name", "main"];
    refused(Some(&url), &usage);
    refused(None, &usage);
    assert_eq!(audits(&db, "agent.account.disabled").await.len(), 1);

    // An expired account can be given up too.
    printed(&admin(
        Some(&url),
        &register("second", "olympus-provider-second"),
    ));
    sqlx::query("UPDATE olympus.provider_account SET status='auth_expired' WHERE name='second'")
        .execute(&db.admin)
        .await
        .expect("expire the account");
    let second = printed(&admin(
        Some(&url),
        &on_account("disable-provider-account", SLUG, "second"),
    ));
    assert_eq!(second["changed"], true);
    assert_eq!(status(&db, "second").await, "disabled");
}

fn prices() -> Value {
    json!({"claude-sonnet-5":{"input":3_000_000,"output":15_000_000,"cache_read":300_000,
        "cache_write":3_750_000}})
}

fn publish<'a>(slug: &'a str, file: &'a Path) -> [&'a str; 5] {
    let file = file.to_str().expect("a UTF-8 path");
    ["publish-pricing", "--slug", slug, "--file", file]
}

async fn revisions(db: &TestDb) -> Vec<(i32, Value, String)> {
    sqlx::query_as(
        "SELECT revision,models,published_by FROM olympus.pricing_revision ORDER BY revision",
    )
    .fetch_all(&db.admin)
    .await
    .expect("read the revisions")
}

#[tokio::test]
async fn admin_pricing() {
    let (db, url, project_id) = project().await;
    let scratch = TempDir::new().expect("scratch directory");
    let file = |name: &str, content: &str| {
        let path = scratch.path().join(name);
        std::fs::write(&path, content).expect("write a price file");
        path
    };
    let good = file("prices.json", &prices().to_string());
    let published = |revision: i32| {
        json!({"event":"pricing_published","project_id":project_id.to_string(),
            "revision":revision})
    };

    for revision in [1, 2] {
        assert_eq!(
            printed(&admin(Some(&url), &publish(SLUG, &good))),
            published(revision)
        );
    }
    let row = |revision| (revision, prices(), "machine:olympus-admin".to_owned());
    assert_eq!(revisions(&db).await, [row(1), row(2)]);

    let children: Vec<Child> = (0..6)
        .map(|_| {
            command(Some(&url), &publish(SLUG, &good))
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("start olympus-admin")
        })
        .collect();
    let mut lines: Vec<Value> = children
        .into_iter()
        .map(|child| printed(&child.wait_with_output().expect("wait for olympus-admin")))
        .collect();
    lines.sort_by_key(|line| line["revision"].as_i64());
    assert_eq!(lines, (3..=8).map(published).collect::<Vec<_>>());
    let audit: Vec<(String, Value)> = (1..=8)
        .map(|revision| audited(json!({"schema_version":1,"revision":revision})))
        .collect();
    let mut events = audits(&db, "usage.pricing.published").await;
    events.sort_by_key(|event| event.1["revision"].as_i64());
    assert_eq!(events, audit);

    let mut bad = prices();
    bad["claude-sonnet-5"]["input"] = json!(-1);
    let bad = file("bad.json", &bad.to_string());
    let text = file("text.json", "not json");
    // Valid prices, so only the size is wrong: 65 KiB.
    let padded = |size: usize| {
        let text = prices().to_string();
        let padding = " ".repeat(size - text.len());
        text + &padding
    };
    let large = file("large.json", &padded(65 * 1024));
    let missing = scratch.path().join("missing.json");
    for path in [&bad, &text, &large, &missing] {
        refused(Some(&url), &publish(SLUG, path));
    }
    refused(Some(&url), &publish("nobody", &good));
    let usage: [&str; 3] = ["publish-pricing", "--slug", SLUG];
    refused(Some(&url), &usage);
    refused(None, &usage);
    assert_eq!(revisions(&db).await.len(), 8);
    assert_eq!(audits(&db, "usage.pricing.published").await.len(), 8);

    // The limit itself is accepted.
    let largest = file("largest.json", &padded(64 * 1024));
    assert_eq!(
        printed(&admin(Some(&url), &publish(SLUG, &largest))),
        published(9)
    );
}
