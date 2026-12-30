//! Runs test commands, each in its own process group. Nothing a command started outlives it: as
//! PID 1 of its container the sandbox kills every other process, which includes those that left
//! the group. Anywhere else only the group is killed.

use std::{io, path::Path, process::Stdio, time::Duration};

use nix::{
    errno::Errno,
    sys::{
        signal::{Signal, kill, killpg},
        wait::{WaitPidFlag, WaitStatus, waitpid},
    },
    unistd::Pid,
};
use olympus_domain::agent_contract::SandboxReply;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

/// Per stream.
const MAX_OUTPUT_BYTES: usize = 128 * 1024;
/// How long output is still read after the command ended: off PID 1, a process that left the
/// group still holds the pipes.
const DRAIN_LIMIT: Duration = Duration::from_millis(200);
/// How long [`Processes::quiesce`] waits for the killed processes. A process in an
/// uninterruptible wait does not end at once.
const REAP_LIMIT: Duration = Duration::from_secs(10);
const REAP_POLL: Duration = Duration::from_millis(10);

/// The process group of the running command. It is killed on drop.
#[derive(Default)]
pub(super) struct Processes(Option<i32>);

impl Drop for Processes {
    fn drop(&mut self) {
        self.kill_all();
    }
}

impl Processes {
    pub(super) fn kill_all(&mut self) {
        // The only failures are processes that are gone and ones that are not ours.
        if let Some(group) = self.0.take() {
            killpg(Pid::from_raw(group), Signal::SIGKILL).ok();
        }
        // Never for any other PID: -1 would be every process of the user.
        if std::process::id() == 1 {
            kill(Pid::from_raw(-1), Signal::SIGKILL).ok();
        }
    }

    /// Kills every process. True when all of them are collected within the limit.
    pub(super) async fn quiesce(&mut self) -> bool {
        self.kill_all();
        let reaped = async {
            while !reap_orphans() {
                tokio::time::sleep(REAP_POLL).await;
            }
        };
        tokio::time::timeout(REAP_LIMIT, reaped).await.is_ok()
    }

    pub(super) async fn run(
        &mut self,
        command: &str,
        repo: &Path,
        limit: Duration,
    ) -> io::Result<SandboxReply> {
        let mut child = Command::new("/bin/sh")
            .args(["-c", command])
            .current_dir(repo)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        self.0 = child.id().and_then(|id| i32::try_from(id).ok());
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let (mut out, mut errors) = (Vec::new(), Vec::new());
        let (mut cut_out, mut cut_errors) = (false, false);
        let mut timed_out = false;
        let status = {
            let reads = async {
                tokio::join!(
                    read_capped(stdout, &mut out, &mut cut_out),
                    read_capped(stderr, &mut errors, &mut cut_errors),
                )
            };
            tokio::pin!(reads);
            let mut drained = false;
            let ended = tokio::time::timeout(limit, async {
                loop {
                    tokio::select! {
                        status = child.wait() => break status,
                        _ = &mut reads, if !drained => drained = true,
                    }
                }
            })
            .await;
            let status = match ended {
                Ok(status) => status?,
                Err(_) => {
                    timed_out = true;
                    self.kill_all();
                    child.wait().await?
                }
            };
            self.kill_all();
            reap_orphans();
            if !drained {
                tokio::time::timeout(DRAIN_LIMIT, &mut reads).await.ok();
            }
            status
        };
        let (stdout, long_out) = decoded(&out);
        let (stderr, long_errors) = decoded(&errors);
        Ok(SandboxReply::Exit {
            code: status.code(),
            stdout,
            stderr,
            timed_out,
            truncated: cut_out || cut_errors || long_out || long_errors,
        })
    }
}

/// PID 1 adopts the orphans and has to collect them. Call it only when no `Child` is waited for.
/// Collects those that have ended and is true when none is left. Anywhere else there is nothing
/// to collect.
fn reap_orphans() -> bool {
    if std::process::id() != 1 {
        return true;
    }
    loop {
        match waitpid(Pid::from_raw(-1), Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) => return false,
            Ok(_) => {}
            Err(error) => return error == Errno::ECHILD,
        }
    }
}

/// Reads to the end, keeping the first bytes. A read error ends the stream.
async fn read_capped(mut reader: impl AsyncRead + Unpin, into: &mut Vec<u8>, cut: &mut bool) {
    let mut chunk = vec![0; 16 * 1024];
    while let Ok(read @ 1..) = reader.read(&mut chunk).await {
        let keep = read.min(MAX_OUTPUT_BYTES - into.len());
        into.extend_from_slice(&chunk[..keep]);
        *cut |= keep < read;
    }
}

/// The text of the bytes, at most as long as the raw limit.
fn decoded(bytes: &[u8]) -> (String, bool) {
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    let long = text.len() > MAX_OUTPUT_BYTES;
    if long {
        let mut end = MAX_OUTPUT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    (text, long)
}
