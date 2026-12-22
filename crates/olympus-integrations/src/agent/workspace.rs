//! The `git` work of an agent Job: clone the input bundle, commit, bundle the result.

use std::path::Path;

use async_trait::async_trait;
use olympus_app::agent::ports::{JobWorkspace, WorkspaceError};
use tokio::process::Command;

use crate::command::{git, stderr, stdout};

pub struct GitJobWorkspace;

/// A `git` command in the workspace. The agent may have written its `.git/config`.
fn git_at(dir: &Path) -> Command {
    let mut command = git();
    command
        .args(["-c", "core.fsmonitor=false"])
        .arg("-C")
        .arg(dir);
    command
}

/// The standard output of a command that must succeed.
async fn succeed(mut command: Command) -> Result<String, WorkspaceError> {
    let output = command.output().await?;
    if !output.status.success() {
        return Err(WorkspaceError::Git(stderr(&output)));
    }
    Ok(stdout(&output))
}

async fn head(dir: &Path) -> Result<String, WorkspaceError> {
    let mut command = git_at(dir);
    command.args(["rev-parse", "--verify", "HEAD"]);
    succeed(command).await
}

#[async_trait]
impl JobWorkspace for GitJobWorkspace {
    async fn clone_bundle(
        &self,
        bundle: &Path,
        dir: &Path,
        sha: &str,
    ) -> Result<(), WorkspaceError> {
        let mut clone = git();
        clone
            .args(["clone", "--quiet", "--no-checkout", "--"])
            .args([bundle, dir]);
        succeed(clone).await?;
        let mut checkout = git_at(dir);
        checkout.args(["checkout", "--quiet", "--detach", sha, "--"]);
        let checked_out = succeed(checkout).await;
        let actual = head(dir).await?;
        if actual != sha {
            return Err(WorkspaceError::HeadMismatch {
                expected: sha.to_owned(),
                actual,
            });
        }
        checked_out.map(|_| ())
    }

    async fn commit_all(
        &self,
        dir: &Path,
        message: &str,
    ) -> Result<Option<String>, WorkspaceError> {
        let mut add = git_at(dir);
        add.args(["add", "--all"]);
        succeed(add).await?;
        let mut status = git_at(dir);
        status.args(["status", "--porcelain"]);
        if succeed(status).await?.is_empty() {
            return Ok(None);
        }
        let mut commit = git_at(dir);
        commit.args([
            "-c",
            "commit.gpgSign=false",
            "commit",
            "--quiet",
            "-m",
            message,
        ]);
        succeed(commit).await?;
        head(dir).await.map(Some)
    }

    async fn bundle_since(
        &self,
        dir: &Path,
        start: &str,
        out: &Path,
    ) -> Result<bool, WorkspaceError> {
        if head(dir).await? == start {
            return Ok(false);
        }
        // `git -C` would resolve a relative path against the workspace.
        let out = std::path::absolute(out)?;
        let mut bundle = git_at(dir);
        bundle
            .args(["bundle", "create", "--quiet"])
            .arg(out)
            .args(["HEAD", &format!("^{start}")]);
        succeed(bundle).await?;
        Ok(true)
    }
}
