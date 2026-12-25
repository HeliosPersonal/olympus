//! `olympus-migrate`: the migration Job. It applies migrations once, after a verified backup.

mod gate;
mod wiring;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use olympus_platform::clock::SystemClock;
use serde_json::{Value, json};

const USAGE: &str = "usage: olympus-migrate up [--skip-backup-gate]
       olympus-migrate lint --above <version> [--dir <migrations>]
       olympus-migrate check-backup

environment: OLYMPUS_MIGRATOR_DATABASE_URL, OLYMPUS_BACKUP_ROOT,
             OLYMPUS_MIGRATE_LOCK_TIMEOUT_SECS (1..=3600, default 300), OLYMPUS_ENV
exit codes:  2 usage or configuration, 3 backup gate, 4 lock timeout, 1 other error";

const DEFAULT_LOCK_TIMEOUT_SECS: u64 = 300;

enum Command {
    Help,
    Up { skip_gate: bool },
    Lint { above: i64, dir: PathBuf },
    CheckBackup,
}

fn parse(args: &[&str]) -> Option<Command> {
    match args {
        ["--help" | "-h"] => Some(Command::Help),
        ["up"] => Some(Command::Up { skip_gate: false }),
        ["up", "--skip-backup-gate"] => Some(Command::Up { skip_gate: true }),
        ["check-backup"] => Some(Command::CheckBackup),
        ["lint", flags @ ..] => parse_lint(flags),
        _ => None,
    }
}

fn parse_lint(mut flags: &[&str]) -> Option<Command> {
    let mut above = None;
    let mut dir = PathBuf::from("migrations");
    while let [flag, value, rest @ ..] = flags {
        match *flag {
            "--above" => above = Some(value.parse().ok()?),
            "--dir" => dir = PathBuf::from(value),
            _ => return None,
        }
        flags = rest;
    }
    let above = above.filter(|_| flags.is_empty())?;
    Some(Command::Lint { above, dir })
}

// reason: composition root reads the process environment
#[allow(clippy::disallowed_methods)]
fn env_lookup(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|value| !value.is_empty())
}

// reason: stdout is the event contract of the command
#[allow(clippy::print_stdout)]
fn emit(line: &Value) {
    println!("{line}");
}

// reason: errors go to the Job log on stderr
#[allow(clippy::print_stderr)]
fn fail(message: &str, code: u8) -> ExitCode {
    eprintln!("olympus-migrate: {message}");
    ExitCode::from(code)
}

fn required(key: &str) -> Result<String, ExitCode> {
    env_lookup(key).ok_or_else(|| fail(&format!("{key} is not set"), 2))
}

fn lock_timeout() -> Result<Duration, ExitCode> {
    let seconds = match env_lookup("OLYMPUS_MIGRATE_LOCK_TIMEOUT_SECS") {
        None => Some(DEFAULT_LOCK_TIMEOUT_SECS),
        Some(raw) => raw.parse().ok().filter(|s| (1..=3600).contains(s)),
    };
    seconds.map(Duration::from_secs).ok_or_else(|| {
        fail(
            "OLYMPUS_MIGRATE_LOCK_TIMEOUT_SECS must be an integer in 1..=3600",
            2,
        )
    })
}

fn check_backup(root: &Path) -> Result<gate::VerifiedBackup, ExitCode> {
    gate::check(root, &SystemClock).map_err(|failure| {
        emit(&json!({"event": "backup_gate_failed", "reason": failure.reason()}));
        fail(&failure.to_string(), 3)
    })
}

async fn up(skip_gate: bool) -> Result<ExitCode, ExitCode> {
    if skip_gate && env_lookup("OLYMPUS_ENV").as_deref() != Some("development") {
        return Err(fail("--skip-backup-gate needs OLYMPUS_ENV=development", 2));
    }
    let url = required("OLYMPUS_MIGRATOR_DATABASE_URL")?;
    let timeout = lock_timeout()?;
    if !skip_gate {
        check_backup(Path::new(&required("OLYMPUS_BACKUP_ROOT")?))?;
    }
    let report = wiring::migrate(url, timeout).await.map_err(|error| {
        let code = if wiring::is_lock_timeout(&error) {
            4
        } else {
            1
        };
        fail(&error.to_string(), code)
    })?;
    emit(&json!({
        "event": "migrated",
        "applied": report.applied,
        "last_version": report.last_version,
        "waited_ms": report.waited_ms,
    }));
    Ok(ExitCode::SUCCESS)
}

fn lint(above: i64, dir: &Path) -> Result<ExitCode, ExitCode> {
    let violations = wiring::lint(dir, above).map_err(|error| fail(&error.to_string(), 1))?;
    for v in &violations {
        emit(&json!({"file": v.file, "rule": v.rule, "line": v.line}));
    }
    Ok(ExitCode::from(u8::from(!violations.is_empty())))
}

async fn run(command: Command) -> Result<ExitCode, ExitCode> {
    match command {
        Command::Help => {
            emit_usage();
            Ok(ExitCode::SUCCESS)
        }
        Command::Up { skip_gate } => up(skip_gate).await,
        Command::Lint { above, dir } => lint(above, &dir),
        Command::CheckBackup => {
            let backup = check_backup(Path::new(&required("OLYMPUS_BACKUP_ROOT")?))?;
            emit(&json!({
                "event": "backup_ok",
                "set_id": backup.set_id,
                "age_hours": backup.age_hours,
            }));
            Ok(ExitCode::SUCCESS)
        }
    }
}

// reason: --help prints the usage on stdout
#[allow(clippy::print_stdout)]
fn emit_usage() {
    println!("{USAGE}");
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(command) = parse(&args) else {
        return fail(USAGE, 2);
    };
    run(command).await.unwrap_or_else(|code| code)
}
