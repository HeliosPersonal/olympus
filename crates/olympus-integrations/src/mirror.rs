//! The bare mirror of each project repository under the repository cache.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

use async_trait::async_trait;
use olympus_app::worktrees::mirror::{MirrorError, MirrorHead, RepositoryMirror};
use olympus_domain::project::is_valid_slug;
use tokio::process::Command;

use crate::{
    command::{git, git_in, stderr, stdout},
    settings::WorktreeSettings,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);
const REMOTE_HEAD: &str = "refs/remotes/origin/HEAD";

pub struct GitMirror {
    cache: PathBuf,
    timeout: Duration,
}

impl GitMirror {
    pub fn new(settings: &WorktreeSettings) -> Self {
        Self {
            cache: settings.repo_cache.clone(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Replaces the time limit of each `git` call.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn dir(&self, slug: &str) -> Result<PathBuf, MirrorError> {
        if !is_valid_slug(slug) {
            return Err(MirrorError::InvalidSlug);
        }
        Ok(self.cache.join(format!("{slug}.git")))
    }

    async fn run(&self, mut command: Command) -> Result<Output, MirrorError> {
        tokio::time::timeout(self.timeout, command.output())
            .await
            .map_err(|_| MirrorError::Timeout)?
            .map_err(MirrorError::Io)
    }

    async fn succeed(&self, command: Command) -> Result<Output, MirrorError> {
        let output = self.run(command).await?;
        if !output.status.success() {
            return Err(MirrorError::Git(stderr(&output)));
        }
        Ok(output)
    }

    /// The default branch that the remote names, when it has a commit.
    async fn remote_default_branch(&self, url: &str) -> Result<String, MirrorError> {
        let mut command = git();
        command.args(["ls-remote", "--symref", url, "HEAD"]);
        let listing = stdout(&self.succeed(command).await?);
        let mut branch = None;
        let mut has_commit = false;
        for line in listing.lines() {
            match line.split_once('\t') {
                Some((value, "HEAD")) => match value.strip_prefix("ref: refs/heads/") {
                    Some(name) => branch = Some(name.to_owned()),
                    None => has_commit = true,
                },
                _ => continue,
            }
        }
        branch
            .filter(|_| has_commit)
            .ok_or(MirrorError::NoDefaultBranch)
    }

    async fn ensure_bare(&self, dir: &Path) -> Result<(), MirrorError> {
        match tokio::fs::symlink_metadata(dir).await {
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let mut command = git();
                command.args(["init", "--quiet", "--bare"]).arg(dir);
                self.succeed(command).await?;
            }
            Err(error) => return Err(error.into()),
            Ok(_) => {
                let mut command = git_in(dir);
                command.args(["rev-parse", "--is-bare-repository"]);
                let output = self.run(command).await?;
                if !output.status.success() || stdout(&output) != "true" {
                    return Err(MirrorError::NotBareRepository(dir.to_path_buf()));
                }
            }
        }
        Ok(())
    }
}

/// An absolute path, a `file://` URL, or an `https://` URL without user information.
fn is_allowed_remote(url: &str) -> bool {
    if url.chars().any(char::is_control) {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        return !authority.is_empty() && !authority.contains('@');
    }
    url.starts_with("file://") || Path::new(url).is_absolute()
}

#[async_trait]
impl RepositoryMirror for GitMirror {
    async fn fetch(&self, slug: &str, remote_url: &str) -> Result<MirrorHead, MirrorError> {
        let dir = self.dir(slug)?;
        if !is_allowed_remote(remote_url) {
            return Err(MirrorError::InvalidRemote);
        }
        let branch = self.remote_default_branch(remote_url).await?;
        self.ensure_bare(&dir).await?;
        // Upstream branches stay apart from the role branches, so pruning cannot reach those.
        let mut command = git_in(&dir);
        command.args([
            "fetch",
            "--quiet",
            "--prune",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            remote_url,
            "+refs/heads/*:refs/remotes/origin/*",
        ]);
        self.succeed(command).await?;
        let mut command = git_in(&dir);
        command.args([
            "symbolic-ref",
            REMOTE_HEAD,
            &format!("refs/remotes/origin/{branch}"),
        ]);
        self.succeed(command).await?;
        self.default_head(slug)
            .await?
            .ok_or(MirrorError::NoDefaultBranch)
    }

    async fn default_head(&self, slug: &str) -> Result<Option<MirrorHead>, MirrorError> {
        let dir = self.dir(slug)?;
        if !tokio::fs::try_exists(&dir).await? {
            return Ok(None);
        }
        let mut command = git_in(&dir);
        command.args(["symbolic-ref", "--quiet", REMOTE_HEAD]);
        let output = self.run(command).await?;
        // Exit 1: the mirror has no default branch yet.
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        if !output.status.success() {
            return Err(MirrorError::Git(stderr(&output)));
        }
        let target = stdout(&output);
        let branch = target
            .strip_prefix("refs/remotes/origin/")
            .ok_or_else(|| MirrorError::Git(format!("unexpected default branch {target:?}")))?
            .to_owned();
        let mut command = git_in(&dir);
        command.args(["rev-parse", "--verify", &format!("{target}^{{commit}}")]);
        let sha = stdout(&self.succeed(command).await?);
        Ok(Some(MirrorHead { branch, sha }))
    }
}
