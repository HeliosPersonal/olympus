//! `olympus-admin`: operator commands that write to the Olympus database.

mod accounts;
mod agent_setup;
mod delivery;
mod register_project;
mod release;

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use accounts::{AccountCommand, AccountError};
use delivery::{DeliveryCommand, DeliveryError};
use olympus_app::{
    capacity::{CapacityControl, CapacityError},
    delivery::ports::AdminError as DeliveryAdminError,
    projects::ProjectError,
};
use olympus_domain::domain::actor::Actor;
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgCapacity, PgPool, PgProjectRegistry,
    agent_jobs::PgJobAdmin,
    delivery::PgDeliveryAdmin,
    profiles::PgRoleProfiles,
    release::PgReleaseEvidence,
    storage::{
        StorageError, pool,
        settings::{DbSettings, SettingsError},
    },
    tools::PgToolLedger,
    usage::PgProviderAccounts,
};
use register_project::{RegisterError, Registration};
use release::{ReleaseCommand, ReleaseError};
use serde_json::json;

const USAGE: &str = "usage: olympus-admin set-job-cap <max_active, 0..=1000>
       olympus-admin register-project --slug <slug> --name <name>
       olympus-admin publish-agent-workflow --slug <slug>
       olympus-admin set-repository --slug <slug> --repo <owner/name> [--ci-workflow <file>] [--agent-image <name@sha256:digest>]
       olympus-admin register-provider-account --slug <slug> --name <name> --secret-ref <secret> [--monthly-fee-usd-micros <n>]
       olympus-admin reactivate-provider-account --slug <slug> --name <name>
       olympus-admin disable-provider-account --slug <slug> --name <name>
       olympus-admin publish-pricing --slug <slug> --file <path>
       olympus-admin protect-path --project-id <uuid> --pattern <pattern>
       olympus-admin publish-role-profile --project-id <uuid> --file <path>
       olympus-admin publish-egress-allowlist --project-id <uuid> --role <role> --hosts-file <path>
       olympus-admin issue-execution-grant --project-id <uuid> --namespace <namespace> --roles <roles> --expires-at <time>
       olympus-admin revoke-execution-grant --project-id <uuid> --grant-id <uuid>
       olympus-admin set-automatic-merge --project-id <uuid> --enabled <true|false>
       olympus-admin register-release-target --slug <slug> --file <path>";

#[derive(Debug, thiserror::Error)]
enum AdminError {
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Pool(#[from] StorageError),
    #[error(transparent)]
    Capacity(#[from] CapacityError),
    #[error(transparent)]
    Register(#[from] RegisterError),
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    #[error(transparent)]
    Account(#[from] AccountError),
    #[error(transparent)]
    Release(#[from] ReleaseError),
    #[error(transparent)]
    Setup(#[from] agent_setup::SetupError),
    #[error("cannot write the result: {0}")]
    Output(#[from] std::io::Error),
}

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

enum Command {
    SetJobCap(i32),
    RegisterProject(Registration),
    Delivery(DeliveryCommand),
    Account(AccountCommand),
    Release(ReleaseCommand),
    Setup(agent_setup::SetupCommand),
}

fn parse(args: &[String]) -> Option<Command> {
    match args {
        [command, value] if command == "set-job-cap" => value
            .parse()
            .ok()
            .filter(|value| (0..=1000).contains(value))
            .map(Command::SetJobCap),
        [command, flags @ ..] if command == "register-project" => {
            register_project::parse(flags).map(Command::RegisterProject)
        }
        [command, flags @ ..] => delivery::parse(command, flags)
            .map(Command::Delivery)
            .or_else(|| accounts::parse(command, flags).map(Command::Account))
            .or_else(|| release::parse(command, flags).map(Command::Release))
            .or_else(|| agent_setup::parse(command, flags).map(Command::Setup)),
        _ => None,
    }
}

async fn connect() -> Result<PgPool, AdminError> {
    let settings = DbSettings::from_lookup(&env_lookup)?;
    Ok(pool::connect(&settings).await?)
}

async fn set_job_cap(max_active: i32) -> Result<(), AdminError> {
    let capacity = PgCapacity::new(connect().await?, Arc::new(SystemClock));
    let actor = Actor::Machine("olympus-admin".into());
    let previous = capacity.set_max_active(&actor, max_active).await?;
    let line = json!({"event":"job_cap_set","previous":previous,"max_active":max_active});
    writeln!(std::io::stdout(), "{line}")?;
    Ok(())
}

async fn register(registration: &Registration) -> Result<(), AdminError> {
    let registry = PgProjectRegistry::new(connect().await?, Arc::new(SystemClock));
    register_project::run(&registry, registration).await?;
    Ok(())
}

async fn administer(command: &DeliveryCommand) -> Result<(), AdminError> {
    let admin = PgDeliveryAdmin::new(connect().await?, Arc::new(SystemClock));
    delivery::run(&admin, command).await?;
    Ok(())
}

async fn manage_accounts(command: AccountCommand) -> Result<(), AdminError> {
    let command = accounts::prepare(command)?;
    let admin = PgProviderAccounts::new(connect().await?, Arc::new(SystemClock));
    accounts::run(&admin, command).await?;
    Ok(())
}

async fn set_up(command: agent_setup::SetupCommand) -> Result<(), AdminError> {
    let pool = connect().await?;
    let clock = Arc::new(SystemClock);
    let profiles = PgRoleProfiles::new(pool.clone(), clock.clone());
    let jobs = PgJobAdmin::new(pool.clone(), clock.clone());
    let tools = PgToolLedger::new(pool.clone(), clock.clone());
    let delivery = PgDeliveryAdmin::new(pool, clock);
    let ports = agent_setup::SetupPorts {
        profiles: &profiles,
        jobs: &jobs,
        tools: &tools,
        delivery: &delivery,
    };
    let line = agent_setup::run(ports, command).await?;
    writeln!(std::io::stdout(), "{line}")?;
    Ok(())
}

async fn register_target(command: &ReleaseCommand) -> Result<(), AdminError> {
    let target = release::read(command)?;
    let port = PgReleaseEvidence::new(connect().await?, Arc::new(SystemClock));
    release::run(&port, command, target).await?;
    Ok(())
}

fn fail(message: &str, code: u8) -> ExitCode {
    // Nothing is left to do when stderr itself cannot be written.
    let _ = writeln!(std::io::stderr(), "{message}");
    ExitCode::from(code)
}

/// A refused value is a usage error, everything else a failure.
fn exit_code(error: &AdminError) -> u8 {
    match error {
        AdminError::Register(RegisterError::Project(
            ProjectError::InvalidSlug | ProjectError::InvalidName,
        ))
        | AdminError::Delivery(DeliveryError::Admin(
            DeliveryAdminError::UnknownProject
            | DeliveryAdminError::InvalidRepository
            | DeliveryAdminError::InvalidWorkflow,
        )) => 2,
        AdminError::Account(error) if error.is_usage() => 2,
        AdminError::Release(error) if error.is_usage() => 2,
        AdminError::Setup(error) if error.is_usage() => 2,
        _ => 1,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = parse(&args) else {
        return fail(USAGE, 2);
    };
    if let Some(name) = olympus_platform::runtime_settings::missing(
        olympus_platform::runtime_settings::Binary::Admin,
        &env_lookup,
    ) {
        return fail(
            &json!({"event":"startup_failed","reason":"missing_config","name":name}).to_string(),
            78,
        );
    }
    let done = match command {
        Command::SetJobCap(max_active) => set_job_cap(max_active).await,
        Command::RegisterProject(registration) => register(&registration).await,
        Command::Delivery(command) => administer(&command).await,
        Command::Account(command) => manage_accounts(command).await,
        Command::Release(command) => register_target(&command).await,
        Command::Setup(command) => set_up(command).await,
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(AdminError::Settings(error)) => {
            let (name, reason) = match error {
                SettingsError::MissingUrl => ("OLYMPUS_DATABASE_URL", "missing_config"),
                SettingsError::InvalidUrl => ("OLYMPUS_DATABASE_URL", "invalid_config"),
                SettingsError::PoolMaxOutOfRange(_) => ("OLYMPUS_DB_POOL_MAX", "invalid_config"),
                SettingsError::PoolMinAboveMax { .. } => ("OLYMPUS_DB_POOL_MIN", "invalid_config"),
                SettingsError::AcquireTimeoutOutOfRange(_) => {
                    ("OLYMPUS_DB_ACQUIRE_TIMEOUT_MS", "invalid_config")
                }
                SettingsError::Invalid { var, .. } => (var, "invalid_config"),
            };
            fail(
                &json!({"event":"startup_failed","reason":reason,"name":name}).to_string(),
                78,
            )
        }
        Err(AdminError::Pool(_)) => fail("olympus-admin: database unavailable", 1),
        Err(error) => fail(&format!("olympus-admin: {error}"), exit_code(&error)),
    }
}
