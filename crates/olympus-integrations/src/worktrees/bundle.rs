//! Moves role work to and from agent Jobs as `git` bundles. A bundle from a Job is untrusted.

use std::{
    io::{ErrorKind, SeekFrom},
    path::Path,
    process::Stdio,
};

use olympus_app::worktrees::ports::WorktreeGitError;
use tokio::{
    fs::File,
    io::{AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, BufReader},
    process::Command,
};

use super::exec::Exec;
use crate::command::{git, git_in, stderr, stdout};

/// The most bytes of the references and prerequisites before the pack of a bundle.
const MAX_HEADER_BYTES: u64 = 1024 * 1024;

/// A `git` command in a directory that was verified to be a worktree of the mirror.
fn git_at(worktree: &Path) -> Command {
    let mut command = git();
    command.arg("-C").arg(worktree);
    command
}

pub(super) async fn create(
    exec: &Exec,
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
    exec.succeed(command).await?;
    let size = tokio::fs::metadata(&out).await?.len();
    if size > limit {
        match tokio::fs::remove_file(&out).await {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => return Err(WorktreeGitError::BundleTooLarge(size)),
        }
    }
    Ok(size)
}

/// Adds the checked objects of a bundle to the mirror and returns the commit that the bundle
/// lists as `HEAD`.
pub(super) async fn read(
    exec: &Exec,
    mirror: &Path,
    worktree: &Path,
    bundle: &Path,
    limit: u64,
) -> Result<String, WorktreeGitError> {
    let bundle = std::path::absolute(bundle)?;
    let meta = tokio::fs::metadata(&bundle).await?;
    if !meta.is_file() {
        return Err(bad("not a regular file"));
    }
    if meta.len() > limit {
        return Err(WorktreeGitError::BundleTooLarge(meta.len()));
    }
    let mut verify = git_at(worktree);
    verify.args(["bundle", "verify", "--quiet"]).arg(&bundle);
    accept(exec, verify).await?;

    let (head, pack) = open_pack(&bundle).await?;
    // Some versions of `git fetch` do not check the objects of a bundle, so the pack is
    // indexed here: `--strict` checks every object and its links before it is kept.
    let mut index = git_in(mirror);
    index
        .args(["index-pack", "--stdin", "--fix-thin", "--strict"])
        .stdin(Stdio::from(pack.into_std().await));
    accept(exec, index).await?;
    let mut exists = git_in(mirror);
    exists.args(["rev-parse", "--verify", &format!("{head}^{{commit}}")]);
    Ok(stdout(&accept(exec, exists).await?))
}

/// The commit that the header lists as `HEAD`, and the file positioned at the pack.
async fn open_pack(bundle: &Path) -> Result<(String, File), WorktreeGitError> {
    let mut reader = BufReader::new(File::open(bundle).await?.take(MAX_HEADER_BYTES));
    let mut line = Vec::new();
    let mut length = 0;
    let mut head = None;
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line).await?;
        if line.last() != Some(&b'\n') {
            return Err(bad("the header does not end"));
        }
        length += read as u64;
        if line == b"\n" {
            break;
        }
        if let Some(sha) = line.strip_suffix(b" HEAD\n")
            && sha.len() == 40
            && sha.iter().all(u8::is_ascii_hexdigit)
        {
            head = Some(String::from_utf8_lossy(sha).into_owned());
        }
    }
    let head = head.ok_or_else(|| bad("the bundle has no HEAD"))?;
    let mut file = reader.into_inner().into_inner();
    file.seek(SeekFrom::Start(length)).await?;
    Ok((head, file))
}

fn bad(reason: &str) -> WorktreeGitError {
    WorktreeGitError::BadBundle(reason.to_owned())
}

/// A command whose failure means that the bundle is bad.
async fn accept(exec: &Exec, command: Command) -> Result<std::process::Output, WorktreeGitError> {
    let output = exec.run(command).await?;
    if !output.status.success() {
        return Err(WorktreeGitError::BadBundle(stderr(&output)));
    }
    Ok(output)
}

pub(super) async fn fast_forward(
    exec: &Exec,
    worktree: &Path,
    sha: &str,
) -> Result<(), WorktreeGitError> {
    let mut merge = git_at(worktree);
    merge.args(["merge", "--ff-only", "--quiet", sha]);
    exec.succeed(merge).await?;
    // `merge` also succeeds without moving when the checkout is already ahead of `sha`.
    let mut head = git_at(worktree);
    head.args(["rev-parse", "--verify", "HEAD"]);
    if stdout(&exec.succeed(head).await?) != sha {
        return Err(WorktreeGitError::Git(
            "the worktree has commits beyond the imported head".to_owned(),
        ));
    }
    Ok(())
}
