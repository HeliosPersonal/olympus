// reason: fixture code may read the environment and spawn the CI completer
#![allow(clippy::disallowed_methods)]
//! The processes of the agent browser fixture (agent-delivery T10): `world`, `orchestrator` and
//! `report`, over a database that `poc_fixture seed` made. Needs `OLYMPUS_TEST_DATABASE_URL`.
#![allow(clippy::print_stdout, clippy::print_stderr)]

#[allow(dead_code)]
#[path = "../tests/agent_slice/mod.rs"]
mod harness;

use std::{path::PathBuf, process::ExitCode};

use harness::{
    Dirs, WorldInfo, orchestrator::run_with, report::report as run_report, world::World,
};
use olympus_domain::ids::RunId;
use olympus_platform::{shutdown, telemetry};
use olympus_testkit::{TEST_APP_PASSWORD, require_database_url};
use serde_json::{Value, json};
use sqlx::{ConnectOptions, PgPool, postgres::PgConnectOptions, postgres::PgPoolOptions};
use uuid::Uuid;

/// The application role has few connections, which the API and the orchestrator share.
const WORLD_CONNECTIONS: u32 = 2;

type Failure = Box<dyn std::error::Error>;

fn flag(args: &[String], name: &str) -> Result<String, Failure> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|at| args.get(at + 1))
        .cloned()
        .ok_or_else(|| format!("{name} is required").into())
}

struct Args {
    database: String,
    dirs: Dirs,
}

impl Args {
    fn read(args: &[String]) -> Result<Self, Failure> {
        let database = flag(args, "--database")?;
        if !database.starts_with("olympus_poc_")
            || !database
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("refusing a database name that does not start with olympus_poc_".into());
        }
        let dirs = Dirs {
            work: PathBuf::from(flag(args, "--work-dir")?),
            artifacts: PathBuf::from(flag(args, "--artifact-root")?),
        };
        Ok(Self { database, dirs })
    }

    /// The superuser of the fixture cluster.
    fn admin_options(&self) -> Result<PgConnectOptions, Failure> {
        let options: PgConnectOptions = require_database_url().parse()?;
        Ok(options.database(&self.database))
    }

    fn app_options(&self) -> Result<PgConnectOptions, Failure> {
        let options = self.admin_options()?;
        Ok(options.username("olympus_app").password(TEST_APP_PASSWORD))
    }
}

/// The line that the launcher waits for.
fn ready(mut line: Value) {
    line["event"] = json!("ready");
    println!("{line}");
}

async fn world(args: &Args) -> Result<(), Failure> {
    let stop = shutdown::signal();
    let _telemetry = telemetry::init_tracing("agent-slice-world");
    let app = PgPoolOptions::new()
        .max_connections(WORLD_CONNECTIONS)
        .connect_with(args.app_options()?)
        .await?;
    let admin = PgPool::connect_with(args.admin_options()?).await?;
    let world = World::start(app, admin, args.dirs.clone()).await?;
    ready(world.info().to_json());
    stop.await;
    Ok(())
}

async fn orchestrator(args: &Args) -> Result<(), Failure> {
    let stop = shutdown::signal();
    // Without a subscriber the errors of the worker and the tool worker are lost.
    let _telemetry = telemetry::init_tracing("agent-slice-orchestrator");
    let written = std::fs::read_to_string(args.dirs.work.join("world.json"))?;
    let info = WorldInfo::from_json(&serde_json::from_str(&written)?)?;
    let key = std::fs::read_to_string(args.dirs.work.join("github-app.pem"))?;
    let url = args.app_options()?.to_url_lossy().to_string();
    ready(json!({}));
    // The local demo (tools/demo.sh) lets the owner take a release to the end.
    let deploy = std::env::var("OLYMPUS_DEMO").is_ok_and(|value| value == "1");
    run_with(&url, &args.dirs, &info, &key, deploy, stop).await?;
    Ok(())
}

async fn report(args: &Args, run: &str) -> Result<(), Failure> {
    let run = RunId(run.parse::<Uuid>()?);
    let admin = PgPool::connect_with(args.admin_options()?).await?;
    println!("{}", run_report(&admin, &args.dirs, run).await?);
    Ok(())
}

async fn command(args: &[String]) -> Result<(), Failure> {
    let parsed = Args::read(args)?;
    match args.first().map(String::as_str) {
        Some("world") => world(&parsed).await,
        Some("orchestrator") => orchestrator(&parsed).await,
        Some("report") => report(&parsed, &flag(args, "--run")?).await,
        _ => Err("usage: agent_slice_fixture world|orchestrator|report [flags]".into()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match command(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("agent_slice_fixture: {error}");
            ExitCode::FAILURE
        }
    }
}
