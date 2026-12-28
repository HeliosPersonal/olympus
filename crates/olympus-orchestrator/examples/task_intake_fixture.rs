// reason: fixture code may read the environment
#![allow(clippy::disallowed_methods)]
//! The task intake worker with a deterministic analyst, for the Rust browser fixture
//! (portfolio-expansion T19). Calls no provider.
//!
//! Needs `OLYMPUS_DATABASE_URL` (the app role of a seeded `olympus_poc_` database) and
//! `OLYMPUS_TEST_FIXTURE_TOKEN`; it refuses any other database. Prints `ready` once it polls.
//!
//! The analyst follows the free text of the draft:
//! - any text: a report export. It asks whether to export the current filters or all data, then
//!   applies the reply. A reply with `current` or `filter` picks the current filters, one with the
//!   word `all` picks all data (`current` wins over `all`); any other reply is asked again.
//! - text containing `[complete]`: a complete brief at once, with no question.
//! - text containing `[fail-once]`: the first attempt fails with `provider_unavailable`; a retry
//!   continues as above. Once per text until the process restarts.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::{
    collections::HashSet,
    process::ExitCode,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use olympus_app::tasks::TaskAnalyst;
use olympus_domain::tasks::{
    ANALYST_SCHEMA_VERSION, AnalystInput, AnalystOutput, AuthorKind, BriefPatch, FailureCode,
};
use olympus_orchestrator::task_intake::TaskIntakeWorker;
use olympus_platform::{clock::SystemClock, shutdown, telemetry};
use olympus_postgres::PgTaskIntakeStore;
use olympus_testkit::database_url_from;
use sqlx::{PgPool, postgres::PgPoolOptions};

const COMPLETE: &str = "[complete]";
const FAIL_ONCE: &str = "[fail-once]";
const QUESTION: &str = "Should the export use the current filters or all data?";
const POLL: Duration = Duration::from_millis(250);

type Failure = Box<dyn std::error::Error>;

#[derive(Default)]
struct ReportExport {
    failed: Mutex<HashSet<String>>,
}

/// The export scope that a reply names.
fn scope_of(reply: &str) -> Option<&'static str> {
    let reply = reply.to_lowercase();
    if reply.contains("current") {
        Some("the current filters")
    } else if reply
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == "all")
    {
        Some("all data")
    } else if reply.contains("filter") {
        Some("the current filters")
    } else {
        None
    }
}

/// A complete brief that exports `scope`. Notes of the owner are kept.
fn brief(input: &AnalystInput, scope: &str) -> BriefPatch {
    BriefPatch {
        title: None,
        notes: input
            .brief
            .notes
            .is_empty()
            .then(|| format!("Assumption: the report is exported as a CSV file of {scope}.")),
        expected_result: Some(format!("The owner downloads a report with {scope}.")),
        acceptance_criteria: Some(vec![
            format!("The export contains {scope}."),
            "The downloaded file opens as CSV.".to_owned(),
        ]),
    }
}

#[async_trait]
impl TaskAnalyst for ReportExport {
    async fn analyze(&self, input: AnalystInput) -> Result<AnalystOutput, FailureCode> {
        if input.source_text.contains(FAIL_ONCE)
            && self
                .failed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(input.source_text.clone())
        {
            return Err(FailureCode::ProviderUnavailable);
        }
        let reply = input
            .messages
            .iter()
            .rev()
            .find(|message| message.author_kind == AuthorKind::Owner);
        let scope = if input.source_text.contains(COMPLETE) {
            Some("all data")
        } else {
            reply.and_then(|message| scope_of(&message.text))
        };
        Ok(AnalystOutput {
            schema_version: ANALYST_SCHEMA_VERSION,
            patch: scope.map(|scope| brief(&input, scope)).unwrap_or_default(),
            question: scope.is_none().then(|| QUESTION.to_owned()),
        })
    }
}

/// Connects only to a local fixture database whose role carries the marker of this fixture.
async fn connect() -> Result<PgPool, Failure> {
    let token = std::env::var("OLYMPUS_TEST_FIXTURE_TOKEN")
        .ok()
        .filter(|token| token.len() >= 32 && token.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or(
            "OLYMPUS_TEST_FIXTURE_TOKEN is required; run through tools/sdd/postgres-fixture.sh",
        )?;
    let url = database_url_from(std::env::var("OLYMPUS_DATABASE_URL").ok().as_deref())
        .map_err(|_| "OLYMPUS_DATABASE_URL must name a disposable local PostgreSQL")?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await?;
    let (database, marker): (String, Option<String>) = sqlx::query_as(
        "SELECT current_database()::text, shobj_description(oid,'pg_authid') FROM pg_roles WHERE rolname=current_user",
    )
    .fetch_one(&pool)
    .await?;
    if !database.starts_with("olympus_poc_")
        || marker != Some(format!("olympus-test-fixture:{token}"))
    {
        return Err("refusing a database that is not the disposable fixture".into());
    }
    Ok(pool)
}

async fn serve() -> Result<(), Failure> {
    let stop = shutdown::signal();
    let _telemetry = telemetry::init_tracing("task-intake-fixture");
    let store = Arc::new(PgTaskIntakeStore::new(
        connect().await?,
        Arc::new(SystemClock),
    ));
    let worker = TaskIntakeWorker::new(store, Arc::<ReportExport>::default());
    println!("ready");
    worker.run(POLL, stop).await;
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("task_intake_fixture: {error}");
            ExitCode::FAILURE
        }
    }
}
