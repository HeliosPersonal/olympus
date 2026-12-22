//! Runs one external command in its own process group, with a time and an output limit.

use std::{io, path::PathBuf, process::Stdio, time::Duration};

use async_trait::async_trait;
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const MAX_STDOUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 1024 * 1024;

pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    /// The whole environment of the child.
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub stdin: Vec<u8>,
}

/// Names the variables only: a value may be a credential.
impl std::fmt::Debug for CommandSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.env.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("CommandSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env", &names)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct CommandOutput {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    /// Stdout passed 64 MiB.
    pub truncated: bool,
}

#[async_trait]
pub trait CommandRunner: Send + Sync {
    async fn run(&self, spec: CommandSpec, limit: Duration) -> io::Result<CommandOutput>;
}

pub struct ProcessRunner;

/// Kills the whole group. An already empty group is not an error.
fn kill(group: Option<Pid>) {
    if let Some(group) = group {
        // The only failures are a group that is gone and one that is not ours.
        killpg(group, Signal::SIGKILL).ok();
    }
}

/// Reads to the end, keeping at most `cap` bytes. `true` when the stream was longer.
async fn read_capped(
    mut reader: impl AsyncRead + Unpin,
    into: &mut Vec<u8>,
    cap: usize,
    on_overflow: impl Fn(),
) -> io::Result<bool> {
    let mut chunk = vec![0; 64 * 1024];
    let mut overflowed = false;
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return Ok(overflowed);
        }
        let keep = read.min(cap - into.len());
        into.extend_from_slice(&chunk[..keep]);
        if keep < read && !overflowed {
            overflowed = true;
            on_overflow();
        }
    }
}

#[async_trait]
impl CommandRunner for ProcessRunner {
    async fn run(&self, spec: CommandSpec, limit: Duration) -> io::Result<CommandOutput> {
        let mut child = Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(spec.env)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        let group = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .map(Pid::from_raw);
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let input = spec.stdin;
        let (mut out, mut errors) = (Vec::new(), Vec::new());

        let all = async {
            let write = async move {
                // A child may exit without reading its input.
                stdin.write_all(&input).await.ok();
            };
            let exit = async {
                let status = child.wait().await;
                // A process left behind would hold the pipes open past the exit.
                kill(group);
                status
            };
            tokio::join!(
                exit,
                write,
                read_capped(stdout, &mut out, MAX_STDOUT_BYTES, || kill(group)),
                read_capped(stderr, &mut errors, MAX_STDERR_BYTES, || {}),
            )
        };
        let finished = tokio::time::timeout(limit, all).await;
        let (exit_code, timed_out, truncated) = match finished {
            Ok((status, (), truncated, stderr_read)) => {
                stderr_read?;
                (status?.code(), false, truncated?)
            }
            Err(_) => {
                kill(group);
                child.wait().await?;
                (None, true, false)
            }
        };
        Ok(CommandOutput {
            stdout: out,
            stderr: String::from_utf8_lossy(&errors).into_owned(),
            exit_code,
            timed_out,
            truncated,
        })
    }
}
