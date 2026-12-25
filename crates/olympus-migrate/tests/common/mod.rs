//! Helpers for the `olympus-migrate` process tests (AC-13, T13).
//!
//! The binary is spawned through `CARGO_BIN_EXE_olympus-migrate`, and every wait has a deadline.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};

/// Upper bound for one `olympus-migrate` process.
pub const DEADLINE: Duration = Duration::from_secs(120);

pub struct Run {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root must exist")
}

pub fn migrations_dir() -> PathBuf {
    repo_root().join("migrations")
}

/// Versions of the files in `migrations/`, sorted.
pub fn migration_versions() -> Vec<i64> {
    let mut versions: Vec<i64> = std::fs::read_dir(migrations_dir())
        .expect("migrations directory")
        .map(|entry| entry.expect("directory entry").file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".sql"))
        .map(|name| name.split('_').next().expect("version prefix").parse().expect("numeric version"))
        .collect();
    versions.sort_unstable();
    versions
}

/// The wall clock as UTC. The binary reads its own clock, so the fixtures need real time.
pub fn now() -> DateTime<Utc> {
    Local::now().with_timezone(&Utc)
}

/// Writes `LATEST.json` in the shape T14 writes it.
pub fn write_latest(
    root: &Path,
    created_at: DateTime<Utc>,
    verified_at: Option<DateTime<Utc>>,
    sha256: Option<&str>,
) {
    let value = serde_json::json!({
        "set_id": "t13-test-set",
        "created_at": created_at.to_rfc3339(),
        "verified_at": verified_at.map(|at| at.to_rfc3339()),
        "db_dump": { "sha256": sha256 },
    });
    std::fs::write(root.join("LATEST.json"), value.to_string()).expect("write LATEST.json");
}

/// Runs `olympus-migrate` with `args`, `envs` set and `unset` removed, and kills it at `deadline`.
pub fn run_migrate(
    args: &[&str],
    envs: &[(&str, String)],
    unset: &[&str],
    deadline: Duration,
) -> Run {
    let scratch = tempfile::tempdir().expect("scratch dir");
    let out_path = scratch.path().join("stdout.txt");
    let err_path = scratch.path().join("stderr.txt");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_olympus-migrate"));
    cmd.args(args)
        .stdout(std::fs::File::create(&out_path).expect("stdout capture"))
        .stderr(std::fs::File::create(&err_path).expect("stderr capture"));
    for name in unset {
        cmd.env_remove(name);
    }
    for (name, value) in envs {
        cmd.env(name, value);
    }
    let mut child = cmd.spawn().expect("spawn olympus-migrate");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll olympus-migrate") {
            break status;
        }
        if started.elapsed() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("olympus-migrate {args:?} did not exit within {deadline:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Run {
        status: status.code(),
        stdout: std::fs::read_to_string(&out_path).unwrap_or_default(),
        stderr: std::fs::read_to_string(&err_path).unwrap_or_default(),
    }
}

/// The last JSON object printed on stdout.
pub fn last_event(stdout: &str) -> serde_json::Value {
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .unwrap_or_else(|| panic!("no JSON event on stdout: {stdout:?}"));
    serde_json::from_str(line).unwrap_or_else(|e| panic!("event {line:?} is not JSON: {e}"))
}
