//! Runs test commands, each in its own process group.

use std::{collections::BTreeSet, io, path::Path, process::Stdio, time::Duration};

use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use olympus_domain::agent_contract::SandboxReply;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

/// Per stream.
const MAX_OUTPUT_BYTES: usize = 128 * 1024;
/// How long output is still read after the command ended: a process left behind holds the pipes.
const DRAIN_LIMIT: Duration = Duration::from_millis(200);

/// The process groups that still run. They are killed on drop.
#[derive(Default)]
pub(super) struct Processes(BTreeSet<i32>);

impl Processes {
    pub(super) fn kill_all(&mut self) {
        for group in std::mem::take(&mut self.0) {
            // The only failures are a group that is gone and one that is not ours.
            killpg(Pid::from_raw(group), Signal::SIGKILL).ok();
        }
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
        let group = child.id().and_then(|id| i32::try_from(id).ok());
        self.0.extend(group);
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
                    if let Some(group) = group {
                        killpg(Pid::from_raw(group), Signal::SIGKILL).ok();
                    }
                    child.wait().await?
                }
            };
            if !drained {
                tokio::time::timeout(DRAIN_LIMIT, &mut reads).await.ok();
            }
            status
        };
        self.0
            .retain(|group| killpg(Pid::from_raw(*group), None::<Signal>).is_ok());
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
