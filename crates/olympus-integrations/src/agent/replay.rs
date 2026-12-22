//! Answers the commands of the adapter from recorded fixtures.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use async_trait::async_trait;
use serde_json::Value;

use super::process::{CommandOutput, CommandRunner, CommandSpec};

pub struct ReplayRunner {
    pub fixture_dir: PathBuf,
    pub case: String,
}

fn output(stdout: Vec<u8>, stderr: String, exit_code: Option<i32>) -> CommandOutput {
    CommandOutput {
        stdout,
        stderr,
        exit_code,
        timed_out: false,
        truncated: false,
    }
}

/// The recorded stream and `meta.json` of one case.
async fn recorded(dir: &Path, name: &str) -> io::Result<CommandOutput> {
    if name.contains(['/', '\\']) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let stdout = tokio::fs::read(dir.join(format!("{name}.jsonl"))).await?;
    let meta = tokio::fs::read(dir.join(format!("{name}.meta.json"))).await?;
    let meta: Value = serde_json::from_slice(&meta)?;
    Ok(output(
        stdout,
        meta["stderr"].as_str().unwrap_or_default().to_owned(),
        meta["exit_code"]
            .as_i64()
            .and_then(|code| i32::try_from(code).ok()),
    ))
}

#[async_trait]
impl CommandRunner for ReplayRunner {
    async fn run(&self, spec: CommandSpec, _limit: Duration) -> io::Result<CommandOutput> {
        let dir = self.fixture_dir.join("claude");
        let text = |name: &str| tokio::fs::read(dir.join(name));
        match spec.args.first().map(String::as_str) {
            Some("--version") => Ok(output(text("version.txt").await?, String::new(), Some(0))),
            Some("--help") => Ok(output(text("help.txt").await?, String::new(), Some(0))),
            _ if self.case == "probe" => {
                let model = spec
                    .args
                    .iter()
                    .skip_while(|arg| *arg != "--model")
                    .nth(1)
                    .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
                recorded(&dir, &format!("probe-{model}")).await
            }
            _ => recorded(&dir, &self.case).await,
        }
    }
}
