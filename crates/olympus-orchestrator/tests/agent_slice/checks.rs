//! The fixture check runner: `require <path>` passes when the verified commit holds the path.

use std::{path::Path, process::Command};

use async_trait::async_trait;
use olympus_app::verification::ports::{CheckRequest, CheckRunner, CheckRunnerError};
use olympus_domain::evidence::{CheckReport, CheckResult, ExitKind};

pub(super) struct FixtureRunner;

fn holds(mirror: &Path, commit: &str, path: &str) -> Result<bool, CheckRunnerError> {
    Command::new("git")
        .arg("--git-dir")
        .arg(mirror)
        .args(["cat-file", "-e", &format!("{commit}:{path}")])
        .env_remove("GIT_DIR")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .map(|output| output.status.success())
        .map_err(|error| CheckRunnerError::Unavailable(Box::new(error)))
}

#[async_trait]
impl CheckRunner for FixtureRunner {
    async fn run(&self, request: &CheckRequest) -> Result<CheckReport, CheckRunnerError> {
        let mut results = Vec::new();
        for command in &request.commands {
            let passed = match command.strip_prefix("require ") {
                Some(path) => holds(&request.mirror_dir, &request.commit_sha, path)?,
                None => false,
            };
            results.push(CheckResult {
                command: command.clone(),
                exit_kind: if passed {
                    ExitKind::Ok
                } else {
                    ExitKind::TestFailed
                },
                exit_code: Some(i32::from(!passed)),
                duration_ms: 0,
                stdout_tail: String::new(),
                stderr_tail: String::new(),
                skipped_tests: Vec::new(),
            });
        }
        Ok(CheckReport {
            environment: "fixture-runner".into(),
            results,
        })
    }
}
