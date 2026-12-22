//! Moves role work to and from agent Jobs as `git` bundles. A bundle from a Job is untrusted.

use std::{io::ErrorKind, path::Path};

use olympus_app::worktrees::ports::WorktreeGitError;
use tokio::process::Command;

use super::{run, succeed};
use crate::command::{git, stderr, stdout};

/// A `git` command in a directory that was verified to be a worktree of the mirror.
fn git_at(worktree: &Path) -> Command {
    let mut command = git();
    command.arg("-C").arg(worktree);
    command
}

pub(super) async fn create(
    worktree: &Path,
    branch: &str,
    out: &Path,
    limit: u64,
) -> Result<u64, WorktreeGitError> {
    // `git -C` would resolve a relative path against the worktree.
    let out = std::path::absolute(out)?;
    let mut command = git_at(worktree);
    command
        .args(["bundle", "create", "--quiet"])
        .arg(&out)
        .args(["HEAD", branch]);
    succeed(command).await?;
    let size = tokio::fs::metadata(&out).await?.len();
    if size > limit {
        match tokio::fs::remove_file(&out).await {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => return Err(WorktreeGitError::BundleTooLarge(size)),
        }
    }
    Ok(size)
}

pub(super) async fn read(
    worktree: &Path,
    bundle: &Path,
    limit: u64,
) -> Result<String, WorktreeGitError> {
    let bundle = std::path::absolute(bundle)?;
    let meta = tokio::fs::metadata(&bundle).await?;
    if !meta.is_file() {
        return Err(WorktreeGitError::BadBundle("not a regular file".to_owned()));
    }
    if meta.len() > limit {
        return Err(WorktreeGitError::BundleTooLarge(meta.len()));
    }
    let mut verify = git_at(worktree);
    verify.args(["bundle", "verify", "--quiet"]).arg(&bundle);
    accept(verify).await?;
    let mut fetch = git_at(worktree);
    fetch
        .args(["-c", "transfer.fsckObjects=true"])
        .args(["fetch", "--quiet", "--no-tags", "--no-recurse-submodules"])
        .arg(&bundle)
        .arg("HEAD");
    accept(fetch).await?;
    let mut head = git_at(worktree);
    head.args(["rev-parse", "--verify", "FETCH_HEAD^{commit}"]);
    Ok(stdout(&accept(head).await?))
}

/// A command whose failure means that the bundle is bad.
async fn accept(command: Command) -> Result<std::process::Output, WorktreeGitError> {
    let output = run(command).await?;
    if !output.status.success() {
        return Err(WorktreeGitError::BadBundle(stderr(&output)));
    }
    Ok(output)
}

pub(super) async fn fast_forward(worktree: &Path, sha: &str) -> Result<(), WorktreeGitError> {
    let mut merge = git_at(worktree);
    merge.args(["merge", "--ff-only", "--quiet", sha]);
    succeed(merge).await?;
    // `merge` also succeeds without moving when the checkout is already ahead of `sha`.
    let mut head = git_at(worktree);
    head.args(["rev-parse", "--verify", "HEAD"]);
    if stdout(&succeed(head).await?) != sha {
        return Err(WorktreeGitError::Git(
            "the worktree has commits beyond the imported head".to_owned(),
        ));
    }
    Ok(())
}
