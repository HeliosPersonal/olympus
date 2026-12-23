// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
//! Seeds and drives the disposable database behind the Rust run screen fixture (T10).
//!
//! Subcommands: `seed`, `advance` and `edit-task`. Needs `OLYMPUS_TEST_DATABASE_URL` (a superuser
//! URL of a disposable local PostgreSQL). Used only by `tests/fixtures/rust-api/launch.mjs`.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{path::PathBuf, process::ExitCode, time::Duration};

use bytes::Bytes;
use futures::stream;
use olympus_app::{
    artifacts::NewArtifact, artifacts::store::ByteStream, artifacts::store::PutLimits,
};
use olympus_blobstore::PvcStore;
use olympus_domain::{domain::actor::Actor, domain::status::NodeKind, ids::MemberId, ids::RunId};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    storage::claims::ClaimConfig, storage::claims::ClaimRef, storage::claims::claim_next,
    storage::migrate, storage::roles, workflow::receipts::CommitOutcome,
    workflow::receipts::FailureClass, workflow::receipts::StepReceipt,
    workflow::receipts::StepResult, workflow::receipts::commit_result,
    workflow::seed::create_project_with_default_workflow, workflow::signals::begin_wait,
};
use olympus_testkit::{
    TEST_APP_PASSWORD, TEST_BACKUP_PASSWORD, TEST_MIGRATOR_PASSWORD, artifact_service::upload,
    new_id, require_database_url,
};
use serde_json::json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

const DEFAULT_DATABASE: &str = "olympus_poc_fixture";
const ISSUER: &str = "http://127.0.0.1:4182";

type Failure = Box<dyn std::error::Error>;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn url_for(user: Option<(&str, &str)>, database: &str) -> Result<String, Failure> {
    let mut url = url::Url::parse(&require_database_url())?;
    url.set_path(database);
    if let Some((name, password)) = user {
        url.set_username(name).map_err(|()| "cannot set user")?;
        url.set_password(Some(password))
            .map_err(|()| "cannot set password")?;
    }
    Ok(url.into())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("seed") => seed(&args).await,
        Some("advance") => advance(&args).await,
        Some("edit-task") => edit_task(&args).await,
        _ => Err("usage: poc_fixture seed|advance|edit-task [flags]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("poc_fixture: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn seed(args: &[String]) -> Result<(), Failure> {
    let database = flag(args, "--database").unwrap_or_else(|| DEFAULT_DATABASE.to_owned());
    if !(database == DEFAULT_DATABASE || database.starts_with("olympus_poc_"))
        || !database
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("refusing a database name that is not olympus_poc_fixture or does not start with olympus_poc_".into());
    }
    let token = std::env::var("OLYMPUS_TEST_FIXTURE_TOKEN").map_err(|_| {
        "OLYMPUS_TEST_FIXTURE_TOKEN is required for a disposable database fixture; run through tools/sdd/postgres-fixture.sh"
    })?;
    let artifact_root =
        PathBuf::from(flag(args, "--artifact-root").ok_or("--artifact-root is required")?);
    let cluster = PgPool::connect(&url_for(None, "postgres")?).await?;
    let passwords = roles::RolePasswords {
        migrator: TEST_MIGRATOR_PASSWORD.into(),
        app: TEST_APP_PASSWORD.into(),
        backup: TEST_BACKUP_PASSWORD.into(),
    };
    roles::ensure_fixture_roles(&cluster, &passwords, &token).await?;
    sqlx::query(&format!(
        "DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)"
    ))
    .execute(&cluster)
    .await?;
    sqlx::query(&format!("CREATE DATABASE \"{database}\""))
        .execute(&cluster)
        .await?;
    cluster.close().await;

    let admin = PgPool::connect(&url_for(None, &database)?).await?;
    roles::bootstrap_database(&admin, &database).await?;
    let migrator = PgPool::connect(&url_for(
        Some(("olympus_migrator", TEST_MIGRATOR_PASSWORD)),
        &database,
    )?)
    .await?;
    migrate::run(&migrator).await?;
    migrator.close().await;
    let app_url = url_for(Some(("olympus_app", TEST_APP_PASSWORD)), &database)?;
    let app = PgPool::connect(&app_url).await?;

    let clock = SystemClock;
    let owner_actor = Actor::Owner(MemberId(new_id()));
    let mut projects = Vec::new();
    for (slug, name) in [
        ("constant-learning", "Constant Learning"),
        ("other-project", "Other project"),
        ("empty", "Empty"),
    ] {
        projects.push(
            create_project_with_default_workflow(&app, &clock, slug, name, &owner_actor)
                .await?
                .0,
        );
    }
    let (main, other, empty) = (projects[0], projects[1], projects[2]);

    let task_main = insert_task(
        &admin,
        main,
        "T-1",
        "Seed task",
        json!({"acceptance_criteria": ["The seeded task can be started from the Rust run screen"]}),
    )
    .await?;
    let task_blocked = insert_task(&admin, main, "T-2", "Blocked seed task", json!({})).await?;
    let task_other = insert_task(&admin, other, "T-9", "Other task", json!({})).await?;
    let run_blocked = insert_run(
        &admin,
        main,
        task_blocked,
        "blocked",
        Some("rework_limit_reached"),
    )
    .await?;
    insert_blocked_step(&admin, main, run_blocked).await?;
    let run_other = insert_run(&admin, other, task_other, "running", None).await?;

    let store = PvcStore::open(artifact_root).await?;
    let body: ByteStream = Box::pin(stream::iter(vec![Ok::<_, std::io::Error>(
        Bytes::from_static(b"SEED-SECRET-B"),
    )]));
    let artifact = upload(
        &app,
        &store,
        &clock,
        NewArtifact {
            project_id: olympus_domain::ids::ProjectId(other),
            run_id: RunId(run_other),
            step_id: None,
            attempt_id: None,
            name: "secret.txt".into(),
            media_type: "text/plain".into(),
            created_by: Actor::Machine("poc-fixture".into()),
        },
        body,
        PutLimits {
            max_bytes: 1 << 20,
            expected_sha256: None,
        },
    )
    .await?;

    insert_member(&admin, "owner", "owner-sub", "Owner", None).await?;
    insert_member(&admin, "observer", "observer-sub", "Observer", Some(main)).await?;

    println!(
        "{}",
        json!({
            "database_url_app": app_url,
            "project_main": main,
            "project_other": other,
            "project_empty": empty,
            "task_main": task_main,
            "task_blocked": task_blocked,
            "run_blocked": run_blocked,
            "project_other_artifact": artifact.id.0,
            "run_other": run_other,
        })
    );
    Ok(())
}

async fn insert_task(
    admin: &PgPool,
    project: Uuid,
    key: &str,
    title: &str,
    brief: serde_json::Value,
) -> Result<Uuid, Failure> {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.task (id,project_id,task_key,revision,title,brief,created_at,updated_at) VALUES ($1,$2,$3,1,$4,$5,now(),now())")
        .bind(id).bind(project).bind(key).bind(title).bind(sqlx::types::Json(brief))
        .execute(admin).await?;
    Ok(id)
}

async fn insert_run(
    admin: &PgPool,
    project: Uuid,
    task: Uuid,
    status: &str,
    reason: Option<&str>,
) -> Result<Uuid, Failure> {
    let workflow: Uuid = sqlx::query(
        "SELECT id FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key='default'",
    )
    .bind(project)
    .fetch_one(admin)
    .await?
    .get("id");
    let run = new_id();
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,status_reason,created_by,created_at,updated_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{\"schema_version\":1,\"max_wall_clock_ms\":7200000,\"max_attempts_per_step\":3,\"max_cost_usd_micros\":null}','{}',1,$5::olympus.run_status,$6,'poc-fixture',now(),now())")
        .bind(run).bind(project).bind(task).bind(workflow).bind(status).bind(reason)
        .execute(admin).await?;
    Ok(run)
}

async fn insert_blocked_step(admin: &PgPool, project: Uuid, run: Uuid) -> Result<(), Failure> {
    sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,status_reason,available_at,created_at,updated_at) VALUES ($1,$2,$3,'developer','agent','blocked','rework_limit_reached',now(),now(),now())")
        .bind(new_id()).bind(project).bind(run).execute(admin).await?;
    Ok(())
}

async fn insert_member(
    admin: &PgPool,
    role: &str,
    subject: &str,
    name: &str,
    grant: Option<Uuid>,
) -> Result<(), Failure> {
    let id = new_id();
    sqlx::query("INSERT INTO olympus.member (id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,$5::olympus.member_role)")
        .bind(id).bind(ISSUER).bind(subject).bind(name).bind(role)
        .execute(admin).await?;
    if let Some(project) = grant {
        sqlx::query("INSERT INTO olympus.project_grant (member_id,project_id) VALUES ($1,$2)")
            .bind(id)
            .bind(project)
            .execute(admin)
            .await?;
    }
    Ok(())
}

async fn advance(args: &[String]) -> Result<(), Failure> {
    let run: Uuid = flag(args, "--run").ok_or("--run is required")?.parse()?;
    let node = flag(args, "--node").ok_or("--node is required")?;
    let result = flag(args, "--result").ok_or("--result is required")?;
    let database = flag(args, "--database").unwrap_or_else(|| DEFAULT_DATABASE.to_owned());
    let app = PgPool::connect(&url_for(
        Some(("olympus_app", TEST_APP_PASSWORD)),
        &database,
    )?)
    .await?;
    let clock = SystemClock;
    let config = ClaimConfig::default();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let claim = loop {
        if let Some(claim) = claim_next(&app, &clock, "poc-fixture", &config).await?
            && claim.run_id.0 == run
            && claim.node_key == node
        {
            break claim;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("no claim for run {run} node {node} within 5 s").into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    if matches!(claim.node_kind, NodeKind::Human | NodeKind::Wait) {
        let mut conn = app.acquire().await?;
        let outcome = begin_wait(&mut conn, &clock, &claim).await?;
        println!("{}", json!({"outcome": format!("{outcome:?}")}));
        return Ok(());
    }
    let result = match result.as_str() {
        "succeeded" => StepResult::Succeeded,
        "failed" => StepResult::Failed {
            class: FailureClass::Permanent,
            message: "fixture failure".into(),
        },
        "gate_passed" => StepResult::GatePassed,
        "gate_failed" => StepResult::GateFailed {
            reason: "fixture gate failure".into(),
        },
        other => return Err(format!("unknown result {other}").into()),
    };
    let outcome = commit_result(
        &app,
        &clock,
        &Actor::Machine("poc-fixture".into()),
        StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: Vec::new(),
            detail: json!({}),
        },
    )
    .await?;
    let value = match outcome {
        CommitOutcome::Committed {
            receipt_id,
            unblocked,
            run_status,
        } => {
            json!({"outcome":"committed","receipt_id":receipt_id,"unblocked":unblocked.iter().map(|s| s.0).collect::<Vec<_>>(),"run_status":run_status})
        }
        CommitOutcome::Duplicate { receipt_id } => {
            json!({"outcome":"duplicate","receipt_id":receipt_id})
        }
        CommitOutcome::Stale => json!({"outcome":"stale"}),
    };
    println!("{value}");
    Ok(())
}

async fn edit_task(args: &[String]) -> Result<(), Failure> {
    let task: Uuid = flag(args, "--task").ok_or("--task is required")?.parse()?;
    let database = flag(args, "--database").unwrap_or_else(|| DEFAULT_DATABASE.to_owned());
    let admin = PgPool::connect(&url_for(None, &database)?).await?;
    let updated = sqlx::query(
        "UPDATE olympus.task SET revision = revision + 1, updated_at = now() WHERE id = $1",
    )
    .bind(task)
    .execute(&admin)
    .await?
    .rows_affected();
    if updated != 1 {
        return Err("task not found".into());
    }
    println!("{}", json!({"task_id": task, "updated": updated}));
    Ok(())
}
