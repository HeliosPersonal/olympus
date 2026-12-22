//! The `git` work of an agent Job: clone the input bundle for the agent, and build the result
//! commit in a repository the agent never touched.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use async_trait::async_trait;
use olympus_app::agent::ports::{JobWorkspace, ResultRequest, WorkspaceError};
use olympus_domain::redact::SecretRegistry;
use tokio::process::Command;

const TIME_LIMIT: Duration = Duration::from_secs(600);
const MAX_BUNDLE_BYTES: u64 = 200 * 1024 * 1024;
/// Where the runner puts the inputs inside the workspace; never part of the result.
const INPUTS_DIR: &str = ".olympus";
const GITLINK: &str = "160000";

/// The environment of every command, besides `PATH`.
const GIT_ENV: [(&str, &str); 9] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_AUTHOR_NAME", "Olympus"),
    ("GIT_AUTHOR_EMAIL", "olympus@localhost"),
    ("GIT_COMMITTER_NAME", "Olympus"),
    ("GIT_COMMITTER_EMAIL", "olympus@localhost"),
];
/// No hooks, no monitor and no look into a nested repository.
const GIT_CONFIG: [&str; 5] = [
    "core.hooksPath=/dev/null",
    "core.attributesFile=/dev/null",
    "core.fsmonitor=false",
    "diff.ignoreSubmodules=all",
    "advice.addEmbeddedRepo=false",
];

pub struct GitJobWorkspace {
    time_limit: Duration,
    max_bundle_bytes: u64,
    search_path: Option<String>,
}

impl Default for GitJobWorkspace {
    fn default() -> Self {
        Self::with_limits(TIME_LIMIT, MAX_BUNDLE_BYTES)
    }
}

impl GitJobWorkspace {
    /// `time_limit` applies to each `git` command.
    pub fn with_limits(time_limit: Duration, max_bundle_bytes: u64) -> Self {
        Self {
            time_limit,
            max_bundle_bytes,
            search_path: None,
        }
    }

    /// The `PATH` of the `git` commands.
    pub fn with_search_path(mut self, search_path: Option<String>) -> Self {
        self.search_path = search_path;
        self
    }

    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command.env_clear().envs(GIT_ENV);
        if let Some(path) = &self.search_path {
            command.env("PATH", path);
        }
        command.arg("--no-pager");
        for setting in GIT_CONFIG {
            command.args(["-c", setting]);
        }
        command.stdin(Stdio::null()).kill_on_drop(true);
        command
    }

    /// A command on a named git directory, so that no repository is discovered.
    fn git_in(&self, git_dir: &Path) -> Command {
        let mut command = self.git();
        command.arg("--git-dir").arg(git_dir);
        command
    }

    /// The standard output of a command that must succeed within the time limit.
    async fn succeed(&self, mut command: Command) -> Result<Vec<u8>, WorkspaceError> {
        let output = tokio::time::timeout(self.time_limit, command.output())
            .await
            .map_err(|_| WorkspaceError::Git("a command passed the time limit".to_owned()))??;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr);
            return Err(WorkspaceError::Git(message.trim().to_owned()));
        }
        Ok(output.stdout)
    }

    /// The one line a command prints.
    async fn line(&self, command: Command) -> Result<String, WorkspaceError> {
        let output = self.succeed(command).await?;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    /// Refuses a new gitlink and a registered value in an added or changed path or blob.
    async fn scan(
        &self,
        git_dir: &Path,
        from: &str,
        to: &str,
        registry: &SecretRegistry,
    ) -> Result<(), WorkspaceError> {
        let rejected = |what: &str| Err(WorkspaceError::Rejected(what.to_owned()));
        let mut diff = self.git_in(git_dir);
        diff.args(["diff-tree", "-r", "-z", "--no-renames", "--no-commit-id"])
            .args([from, to]);
        let listing = self.succeed(diff).await?;
        // `:<old mode> <new mode> <old id> <new id> <status>\0<path>\0`, repeated.
        let mut fields = listing.split(|byte| *byte == 0);
        while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
            let meta = String::from_utf8_lossy(meta);
            let mut words = meta.split(' ').skip(1);
            let (Some(mode), Some(_), Some(id)) = (words.next(), words.next(), words.next()) else {
                return Err(WorkspaceError::Git("unreadable diff".to_owned()));
            };
            if mode == "000000" {
                continue;
            }
            if registry.found_in(path) {
                return rejected("a path holds a secret");
            }
            if mode == GITLINK {
                return rejected("the result adds a gitlink");
            }
            let mut blob = self.git_in(git_dir);
            blob.args(["cat-file", "blob", id]);
            if registry.found_in(&self.succeed(blob).await?) {
                return rejected("a file holds a secret");
            }
        }
        Ok(())
    }

    /// Builds the commit and its bundle inside `git_dir`, a directory that does not exist yet.
    async fn build(
        &self,
        request: &ResultRequest<'_>,
        git_dir: &Path,
    ) -> Result<Option<(String, PathBuf)>, WorkspaceError> {
        let start = request.start;
        // `git` would resolve a relative path against the work tree.
        let tree = std::path::absolute(request.tree)?;
        if !tokio::fs::symlink_metadata(&tree).await?.is_dir() {
            return Err(WorkspaceError::Rejected(
                "the workspace is not a directory".to_owned(),
            ));
        }
        let mut clone = self.git();
        clone
            .args(["clone", "--quiet", "--bare", "--"])
            .args([request.input_bundle, git_dir]);
        self.succeed(clone).await?;

        let in_tree = || {
            let mut command = self.git_in(git_dir);
            command
                .args(["-c", "core.bare=false", "--work-tree"])
                .arg(&tree);
            command.current_dir(&tree);
            command
        };
        let mut read = self.git_in(git_dir);
        read.args(["read-tree", start]);
        self.succeed(read).await?;
        let mut add = in_tree();
        add.args(["add", "--all"]);
        self.succeed(add).await?;
        // Not an ignore rule, which a `.gitignore` of the agent could take back.
        let mut reset = in_tree();
        reset.args(["reset", "--quiet", start, "--", INPUTS_DIR]);
        self.succeed(reset).await?;

        let mut write = self.git_in(git_dir);
        write.arg("write-tree");
        let result = self.line(write).await?;
        let mut parse = self.git_in(git_dir);
        parse.args(["rev-parse", "--verify", &format!("{start}^{{tree}}")]);
        let before = self.line(parse).await?;
        if result == before {
            return Ok(None);
        }
        self.scan(git_dir, &before, &result, request.registry)
            .await?;

        let mut commit = self.git_in(git_dir);
        commit
            .args(["-c", "commit.gpgSign=false", "commit-tree", &result])
            .args(["-p", start, "-m", request.message]);
        let commit = self.line(commit).await?;
        let mut update = self.git_in(git_dir);
        update.args(["update-ref", "--no-deref", "HEAD", &commit]);
        self.succeed(update).await?;

        let bundle = std::path::absolute(git_dir.join("result.bundle"))?;
        let mut create = self.git_in(git_dir);
        create
            .args(["bundle", "create", "--quiet"])
            .arg(&bundle)
            .args(["HEAD", &format!("^{start}")]);
        self.succeed(create).await?;
        if tokio::fs::metadata(&bundle).await?.len() > self.max_bundle_bytes {
            return Err(WorkspaceError::TooLarge("the result bundle".to_owned()));
        }
        Ok(Some((commit, bundle)))
    }
}

#[async_trait]
impl JobWorkspace for GitJobWorkspace {
    async fn clone_bundle(
        &self,
        bundle: &Path,
        dir: &Path,
        sha: &str,
    ) -> Result<(), WorkspaceError> {
        let mut clone = self.git();
        clone
            .args(["clone", "--quiet", "--no-checkout", "--"])
            .args([bundle, dir]);
        self.succeed(clone).await?;
        let mut checkout = self.git();
        checkout
            .arg("-C")
            .arg(dir)
            .args(["checkout", "--quiet", "--detach", sha, "--"]);
        let checked_out = self.succeed(checkout).await;
        let mut head = self.git();
        head.arg("-C")
            .arg(dir)
            .args(["rev-parse", "--verify", "HEAD"]);
        let actual = self.line(head).await?;
        if actual != sha {
            return Err(WorkspaceError::HeadMismatch {
                expected: sha.to_owned(),
                actual,
            });
        }
        checked_out.map(|_| ())
    }

    async fn bundle_result(
        &self,
        request: ResultRequest<'_>,
    ) -> Result<Option<String>, WorkspaceError> {
        // A new name each time, next to `out` and so outside the workspace.
        let git_dir = std::path::absolute(request.out)?
            .with_file_name(format!("result-{}.git", uuid::Uuid::now_v7()));
        let built = self.build(&request, &git_dir).await;
        let published = match built {
            Ok(Some((commit, bundle))) => {
                // A rename replaces whatever is at `out`; it writes through no link.
                tokio::fs::rename(&bundle, request.out)
                    .await
                    .map(|()| Some(commit))
                    .map_err(WorkspaceError::Io)
            }
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        match tokio::fs::remove_dir_all(&git_dir).await {
            // Nothing was created when the first command failed.
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, "the result repository was not removed");
            }
            _ => {}
        }
        published
    }
}
