//! `olympus-admin`: operator commands that write to the Olympus database.

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use olympus_app::capacity::{CapacityControl, CapacityError};
use olympus_domain::domain::actor::Actor;
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity,
    storage::{
        StorageError, pool,
        settings::{DbSettings, SettingsError},
    },
};
use serde_json::json;

const USAGE: &str = "usage: olympus-admin set-job-cap <max_active, 0..=1000>";

#[derive(Debug, thiserror::Error)]
enum AdminError {
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Pool(#[from] StorageError),
    #[error(transparent)]
    Capacity(#[from] CapacityError),
    #[error("cannot write the result: {0}")]
    Output(#[from] std::io::Error),
}

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn parse(args: &[String]) -> Option<i32> {
    match args {
        [command, value] if command == "set-job-cap" => value
            .parse()
            .ok()
            .filter(|value| (0..=1000).contains(value)),
        _ => None,
    }
}

async fn set_job_cap(max_active: i32) -> Result<(), AdminError> {
    let settings = DbSettings::from_lookup(&env_lookup)?;
    let pool = pool::connect(&settings).await?;
    let capacity = PgCapacity::new(pool, Arc::new(SystemClock));
    let actor = Actor::Machine("olympus-admin".into());
    let previous = capacity.set_max_active(&actor, max_active).await?;
    let line = json!({"event":"job_cap_set","previous":previous,"max_active":max_active});
    writeln!(std::io::stdout(), "{line}")?;
    Ok(())
}

fn fail(message: &str, code: u8) -> ExitCode {
    // Nothing is left to do when stderr itself cannot be written.
    let _ = writeln!(std::io::stderr(), "{message}");
    ExitCode::from(code)
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(max_active) = parse(&args) else {
        return fail(USAGE, 2);
    };
    match set_job_cap(max_active).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&format!("olympus-admin: {error}"), 1),
    }
}
