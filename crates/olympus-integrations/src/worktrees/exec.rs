//! Runs `git` under a time limit, and reads long output without holding all of it.

use std::{
    process::{Output, Stdio},
    time::Duration,
};

use olympus_app::worktrees::ports::WorktreeGitError;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
};

use crate::command::stderr;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);

/// The most bytes that are read from a listing.
const MAX_LISTING_BYTES: u64 = 64 * 1024 * 1024;

pub(super) struct Exec {
    pub(super) timeout: Duration,
}

impl Default for Exec {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

/// How the reading of a listing ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Listing {
    Complete,
    /// The caller or the size limit stopped it, and `git` was killed.
    Stopped,
}

impl Exec {
    /// Dropping the command kills the process, so a timeout leaves nothing running.
    pub(super) async fn run(&self, command: Command) -> Result<Output, WorktreeGitError> {
        Ok(
            tokio::time::timeout(self.timeout, crate::command::output(command))
                .await
                .map_err(|_| WorktreeGitError::Timeout)??,
        )
    }

    pub(super) async fn succeed(&self, command: Command) -> Result<Output, WorktreeGitError> {
        let output = self.run(command).await?;
        if !output.status.success() {
            return Err(WorktreeGitError::Git(stderr(&output)));
        }
        Ok(output)
    }

    /// Exit 0 is true and exit 1 is false; anything else is an error.
    pub(super) async fn answer(&self, command: Command) -> Result<bool, WorktreeGitError> {
        let output = self.run(command).await?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(WorktreeGitError::Git(stderr(&output))),
        }
    }

    /// Hands each NUL-terminated field of the output to `take`, until it returns false.
    pub(super) async fn listing(
        &self,
        command: Command,
        take: impl FnMut(&[u8]) -> Result<bool, WorktreeGitError>,
    ) -> Result<Listing, WorktreeGitError> {
        tokio::time::timeout(self.timeout, read_fields(command, take))
            .await
            .map_err(|_| WorktreeGitError::Timeout)?
    }
}

async fn read_fields(
    mut command: Command,
    mut take: impl FnMut(&[u8]) -> Result<bool, WorktreeGitError>,
) -> Result<Listing, WorktreeGitError> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut group = crate::command::GitGroup::new(&child);
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| WorktreeGitError::Git("git has no output pipe".to_owned()))?;
    // One byte more than the limit, so that reaching it is visible.
    let mut reader = BufReader::new(stdout.take(MAX_LISTING_BYTES + 1));
    let mut field = Vec::new();
    let mut total = 0;
    loop {
        field.clear();
        let read = reader.read_until(0, &mut field).await?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if field.last() == Some(&0) {
            field.pop();
        }
        if total > MAX_LISTING_BYTES || !take(&field)? {
            child.kill().await?;
            return Ok(Listing::Stopped);
        }
    }
    let status = child.wait().await?;
    group.disarm();
    if !status.success() {
        return Err(WorktreeGitError::Git(format!("git ended with {status}")));
    }
    Ok(Listing::Complete)
}
