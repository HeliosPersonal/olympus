//! Merges two commits in the bare mirror without a worktree, an index or a checkout.

use std::{io::ErrorKind, path::Path, process::Output, time::Duration};

use async_trait::async_trait;
use olympus_app::{
    verification::ports::{CompositionRepository, Merge},
    worktrees::ports::WorktreeGitError,
};
use olympus_domain::evidence::TreeEntry;
use tokio::process::Command;

use super::{GitWorktrees, check_sha, exec::Listing};
use crate::command::{git_in, stderr, stdout};

const VERIFY_REFS: &str = "refs/olympus/verify/";
/// A lock of a ref that is older than this was left by a `git` that stopped.
const STALE_LOCK: Duration = Duration::from_secs(600);
/// The tree without entries, which every SHA-1 repository knows.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

impl GitWorktrees {
    /// `git` on the mirror, with attributes read from a tree that has none.
    async fn in_mirror(&self, slug: &str) -> Result<Command, WorktreeGitError> {
        let mut command = git_in(self.mirror(slug).await?);
        command.env("GIT_ATTR_SOURCE", EMPTY_TREE);
        Ok(command)
    }
}

/// Removes a lock that no live `git` can still hold. A younger one makes `git` fail.
async fn remove_stale_lock(lock: &Path) -> Result<(), WorktreeGitError> {
    let modified = match tokio::fs::metadata(lock).await {
        Ok(meta) => meta.modified()?,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if modified.elapsed().is_ok_and(|age| age > STALE_LOCK) {
        match tokio::fs::remove_file(lock).await {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

/// The first NUL-terminated field is the tree; after a conflict the others are paths.
fn merged(output: &Output) -> Result<Merge, WorktreeGitError> {
    let conflicted = match output.status.code() {
        Some(0) => false,
        Some(1) => true,
        _ => return Err(WorktreeGitError::Git(stderr(output))),
    };
    let mut fields = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .map(|field| String::from_utf8_lossy(field).into_owned());
    let tree_sha = fields
        .next()
        .ok_or_else(|| WorktreeGitError::Git("merge-tree named no tree".to_owned()))?;
    if !conflicted {
        return Ok(Merge::Clean { tree_sha });
    }
    let mut paths: Vec<String> = fields.collect();
    paths.sort();
    paths.dedup();
    Ok(Merge::Conflicts(paths))
}

/// `<mode> <type> <object>\t<path>`.
fn entry(field: &[u8]) -> Result<TreeEntry, WorktreeGitError> {
    let bad = || WorktreeGitError::Git("unreadable tree entry".to_owned());
    let line = std::str::from_utf8(field).map_err(|_| bad())?;
    let (meta, path) = line.split_once('\t').ok_or_else(bad)?;
    let mut meta = meta.split(' ');
    let (Some(mode), Some(_), Some(object_id)) = (meta.next(), meta.next(), meta.next()) else {
        return Err(bad());
    };
    Ok(TreeEntry {
        path: path.to_owned(),
        mode: mode.to_owned(),
        object_id: object_id.to_owned(),
    })
}

#[async_trait]
impl CompositionRepository for GitWorktrees {
    async fn merge_tree(
        &self,
        slug: &str,
        base_sha: &str,
        developer_sha: &str,
        qa_sha: &str,
    ) -> Result<Merge, WorktreeGitError> {
        check_sha(base_sha)?;
        check_sha(developer_sha)?;
        check_sha(qa_sha)?;
        let mut command = self.in_mirror(slug).await?;
        command.args([
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            "--no-messages",
            &format!("--merge-base={base_sha}"),
            developer_sha,
            qa_sha,
        ]);
        merged(&self.exec.run(command).await?)
    }

    async fn commit_tree(
        &self,
        slug: &str,
        tree_sha: &str,
        parents: &[String],
        message: &str,
    ) -> Result<String, WorktreeGitError> {
        check_sha(tree_sha)?;
        let mut command = self.in_mirror(slug).await?;
        command
            .env("GIT_AUTHOR_DATE", "@0 +0000")
            .env("GIT_COMMITTER_DATE", "@0 +0000")
            .args(["commit-tree", tree_sha]);
        for parent in parents {
            check_sha(parent)?;
            command.args(["-p", parent]);
        }
        command.args(["-m", message]);
        Ok(stdout(&self.exec.succeed(command).await?))
    }

    async fn pin(
        &self,
        slug: &str,
        reference: &str,
        commit_sha: &str,
    ) -> Result<(), WorktreeGitError> {
        if !reference.starts_with(VERIFY_REFS) {
            return Err(WorktreeGitError::Git(format!(
                "{reference:?} is not a verification ref"
            )));
        }
        check_sha(commit_sha)?;
        let lock = self.mirror(slug).await?.join(format!("{reference}.lock"));
        remove_stale_lock(&lock).await?;
        let mut command = self.in_mirror(slug).await?;
        command.args(["update-ref", reference, commit_sha]);
        self.exec.succeed(command).await?;
        Ok(())
    }

    async fn resolve(
        &self,
        slug: &str,
        reference: &str,
    ) -> Result<Option<(String, String)>, WorktreeGitError> {
        let mut command = self.in_mirror(slug).await?;
        command.args(["rev-parse", "--verify", "--quiet"]);
        command.arg(format!("{reference}^{{commit}}"));
        let output = self.exec.run(command).await?;
        let commit = match output.status.code() {
            Some(0) => stdout(&output),
            Some(1) => return Ok(None),
            _ => return Err(WorktreeGitError::Git(stderr(&output))),
        };
        let mut command = self.in_mirror(slug).await?;
        command.args(["rev-parse", "--verify"]);
        command.arg(format!("{commit}^{{tree}}"));
        let tree = stdout(&self.exec.succeed(command).await?);
        Ok(Some((commit, tree)))
    }

    async fn entries(
        &self,
        slug: &str,
        commit_sha: &str,
        prefixes: &[String],
    ) -> Result<Vec<TreeEntry>, WorktreeGitError> {
        if prefixes.is_empty() {
            return Ok(Vec::new());
        }
        check_sha(commit_sha)?;
        let mut command = self.in_mirror(slug).await?;
        command
            .args(["ls-tree", "-r", "-z", "--full-tree", commit_sha, "--"])
            .args(prefixes);
        let mut entries = Vec::new();
        let listing = self
            .exec
            .listing(command, |field| {
                entries.push(entry(field)?);
                Ok(true)
            })
            .await?;
        match listing {
            Listing::Complete => Ok(entries),
            Listing::Stopped => Err(WorktreeGitError::Git(
                "the tree listing is over the limit".to_owned(),
            )),
        }
    }
}
