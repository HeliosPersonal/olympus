// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
//! Gives the run of the Rust run screen fixture a release candidate, for the approval page tests.
//!
//! Subcommands: `seed` and `confirm`. Needs `OLYMPUS_TEST_DATABASE_URL` (a superuser URL of a disposable local
//! PostgreSQL) already seeded by `poc_fixture`. Used only by `tests/fixtures/rust-api/launch.mjs`.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{process::ExitCode, sync::Arc};

use olympus_app::release::approval::{ReleaseApproval, ReportOutcome};
use olympus_domain::{
    clock::SharedClock,
    ids::{ProjectId, RunId},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::release::PgReleaseApproval;
use olympus_testkit::{
    TEST_APP_PASSWORD,
    release::{
        claim_request, deploy_caller, insert_release_target, release_digest, report_request,
        seed_qualified_candidate,
    },
    require_database_url,
};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

const DATABASE: &str = "olympus_poc_fixture";

type Failure = Box<dyn std::error::Error>;

struct Pools {
    app: PgPool,
    admin: PgPool,
}

async fn pools() -> Result<Pools, Failure> {
    let mut url = url::Url::parse(&require_database_url())?;
    url.set_path(DATABASE);
    let admin = PgPool::connect(url.as_str()).await?;
    url.set_username("olympus_app")
        .map_err(|()| "cannot set user")?;
    url.set_password(Some(TEST_APP_PASSWORD))
        .map_err(|()| "cannot set password")?;
    let app = PgPool::connect(url.as_str()).await?;
    Ok(Pools { app, admin })
}

async fn seed(pools: &Pools, run: RunId) -> Result<(), Failure> {
    let project: Uuid = sqlx::query_scalar("SELECT project_id FROM olympus.run WHERE id = $1")
        .bind(run.as_uuid())
        .fetch_one(&pools.admin)
        .await?;
    let project = ProjectId(project);
    let clock: SharedClock = Arc::new(SystemClock);
    insert_release_target(&pools.admin, project).await;
    seed_qualified_candidate(
        &pools.app,
        &pools.admin,
        clock,
        project,
        run,
        &release_digest('1'),
    )
    .await;
    println!("{}", json!({"seeded": true}));
    Ok(())
}

/// Claims the approval of the run and reports a successful rollout, as the Helios guard would.
async fn confirm(pools: &Pools, run: RunId) -> Result<(), Failure> {
    let (approval_id, project, target, image_digest, source_sha, operation_key): (
        Uuid,
        Uuid,
        String,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT approval_id, project_id, target, image_digest, source_sha, operation_key FROM olympus.release_approval WHERE run_id = $1",
    )
    .bind(run.as_uuid())
    .fetch_one(&pools.admin)
    .await?;
    let caller = deploy_caller(ProjectId(project));
    let subject = json!({"target":target,"image_digest":image_digest,"source_sha":source_sha});
    let port = PgReleaseApproval::new(pools.app.clone(), Arc::new(SystemClock));
    port.claim(&caller, claim_request(approval_id, &subject, "4242"))
        .await
        .map_err(|error| format!("claim refused: {error:?}"))?;
    let report = report_request(&operation_key, "4242", &image_digest, chrono::Utc::now());
    match port.report(&caller, report).await {
        Ok(ReportOutcome::Confirmed) => {}
        Ok(_) => return Err("the report was not confirmed".into()),
        Err(error) => return Err(format!("report refused: {error:?}").into()),
    }
    println!("{}", json!({"confirmed": true}));
    Ok(())
}

async fn run_command(args: &[String]) -> Result<(), Failure> {
    let run = args
        .iter()
        .position(|a| a == "--run")
        .and_then(|i| args.get(i + 1))
        .ok_or("--run is required")?;
    let run = RunId(run.parse()?);
    match args.first().map(String::as_str) {
        Some("seed") => seed(&pools().await?, run).await,
        Some("confirm") => confirm(&pools().await?, run).await,
        _ => Err("usage: release_fixture <seed|confirm> --run <uuid>".into()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run_command(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
