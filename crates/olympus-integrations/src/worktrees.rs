//! The linked worktrees of the mirrors, under the worktree root.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    command::{git_in, stderr, stdout},
    settings::WorktreeSettings,
};
use async_trait::async_trait;
use olympus_app::worktrees::ports::{
    Checkout, DirState, TreeScan, WorktreeGitError, WorktreeRepository,
};
use olympus_domain::{
    ids::RunId,
    project::is_valid_slug,
    workflow::{role_branch::run_of_worktree_dir, scope::ChangedPath},
};
use tokio::sync::Mutex;

mod bundle;
mod composition;
mod diff;
mod exec;
mod incoming;
mod registry;
mod tree;

use exec::Exec;

pub struct GitWorktrees {
    cache: PathBuf,
    root: PathBuf,
    bundle_max_bytes: u64,
    exec: Exec,
    /// Held while marked packs are written, kept or removed, so that no read removes a pack
    /// that another one is writing or that is being accepted.
    incoming: Mutex<()>,
}

impl GitWorktrees {
    pub fn new(settings: &WorktreeSettings) -> Self {
        Self {
            cache: settings.repo_cache.clone(),
            root: settings.worktree_root.clone(),
            bundle_max_bytes: settings.bundle_max_bytes,
            exec: Exec::default(),
            incoming: Mutex::new(()),
        }
    }

    /// Replaces the time limit of each `git` call.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.exec = Exec { timeout };
        self
    }

    /// The mirror of a project, checked to be a bare repository.
    async fn mirror(&self, slug: &str) -> Result<PathBuf, WorktreeGitError> {
        if !is_valid_slug(slug) {
            return Err(WorktreeGitError::Git("invalid project slug".to_owned()));
        }
        let dir = self.mirror_dir(slug);
        let mut command = git_in(&dir);
        command.args(["rev-parse", "--is-bare-repository"]);
        if stdout(&self.exec.succeed(command).await?) != "true" {
            return Err(WorktreeGitError::Git(
                "the mirror is not a bare repository".to_owned(),
            ));
        }
        Ok(dir)
    }

    /// `<root>/<dir>` for one path component that neither is a symlink nor leaves the root.
    async fn dir_path(&self, dir: &str) -> Result<PathBuf, WorktreeGitError> {
        let path = self.entry(dir)?;
        match tokio::fs::symlink_metadata(&path).await {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(path),
            Err(error) => Err(error.into()),
            Ok(meta) if meta.is_symlink() => Err(escape(dir)),
            Ok(_) => {
                let root = tokio::fs::canonicalize(&self.root).await?;
                if tokio::fs::canonicalize(&path).await?.starts_with(root) {
                    Ok(path)
                } else {
                    Err(escape(dir))
                }
            }
        }
    }

    fn entry(&self, dir: &str) -> Result<PathBuf, WorktreeGitError> {
        if matches!(dir, "" | "." | "..") || dir.starts_with('-') || dir.contains(['/', '\\', '\0'])
        {
            return Err(escape(dir));
        }
        Ok(self.root.join(dir))
    }

    /// The path of a directory that is a worktree of the mirror.
    async fn checkout(&self, slug: &str, dir: &str) -> Result<PathBuf, WorktreeGitError> {
        let path = self.dir_path(dir).await?;
        let mirror = self.mirror(slug).await?;
        match registry::admin_dir(&mirror, &path).await? {
            Some(_) => Ok(path),
            None => Err(WorktreeGitError::Git(format!(
                "{dir:?} is not a worktree of the mirror"
            ))),
        }
    }
}

fn escape(dir: &str) -> WorktreeGitError {
    WorktreeGitError::PathEscape(dir.to_owned())
}

fn check_sha(sha: &str) -> Result<(), WorktreeGitError> {
    if sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(WorktreeGitError::Git(format!("{sha:?} is not a commit id")))
    }
}

fn check_branch(branch: &str) -> Result<(), WorktreeGitError> {
    if branch.starts_with("olympus/") {
        Ok(())
    } else {
        Err(WorktreeGitError::Git(format!(
            "{branch:?} is not a role branch"
        )))
    }
}

#[async_trait]
impl WorktreeRepository for GitWorktrees {
    async fn has_commit(&self, slug: &str, sha: &str) -> Result<bool, WorktreeGitError> {
        check_sha(sha)?;
        let mut command = git_in(self.mirror(slug).await?);
        command.args(["cat-file", "-e", &format!("{sha}^{{commit}}")]);
        Ok(self.exec.run(command).await?.status.success())
    }

    async fn branch_head(
        &self,
        slug: &str,
        branch: &str,
    ) -> Result<Option<String>, WorktreeGitError> {
        check_branch(branch)?;
        let mut command = git_in(self.mirror(slug).await?);
        command.args(["rev-parse", "--verify", "--quiet"]);
        command.arg(format!("refs/heads/{branch}^{{commit}}"));
        let output = self.exec.run(command).await?;
        match output.status.code() {
            Some(0) => Ok(Some(stdout(&output))),
            Some(1) => Ok(None),
            _ => Err(WorktreeGitError::Git(stderr(&output))),
        }
    }

    async fn inspect(&self, slug: &str, dir: &str) -> Result<DirState, WorktreeGitError> {
        let path = self.entry(dir)?;
        let mirror = self.mirror(slug).await?;
        match tokio::fs::symlink_metadata(&path).await {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(DirState::Absent),
            Err(error) => return Err(error.into()),
            Ok(meta) if !meta.is_dir() => return Ok(DirState::Foreign),
            Ok(_) => {}
        }
        let Some(admin) = registry::admin_dir(&mirror, &path).await? else {
            return Ok(DirState::Foreign);
        };
        // A locked registration is a `worktree add` that did not finish.
        if tokio::fs::try_exists(admin.join("locked")).await? {
            return Ok(DirState::Foreign);
        }
        let mut command = git_in(&admin);
        command.args(["rev-parse", "--verify", "HEAD^{commit}"]);
        let head_sha = stdout(&self.exec.succeed(command).await?);
        let mut command = git_in(&admin);
        command.args(["symbolic-ref", "--quiet", "HEAD"]);
        let output = self.exec.run(command).await?;
        let branch = match output.status.code() {
            Some(0) => stdout(&output)
                .strip_prefix("refs/heads/")
                .map(str::to_owned),
            // A detached head.
            Some(1) => None,
            _ => return Err(WorktreeGitError::Git(stderr(&output))),
        };
        Ok(DirState::Worktree(Checkout { head_sha, branch }))
    }

    async fn add(
        &self,
        slug: &str,
        dir: &str,
        branch: &str,
        base: Option<&str>,
    ) -> Result<PathBuf, WorktreeGitError> {
        let path = self.dir_path(dir).await?;
        check_branch(branch)?;
        if let Some(base) = base {
            check_sha(base)?;
        }
        let mirror = self.mirror(slug).await?;
        tokio::fs::create_dir_all(&self.root).await?;
        // A killed `add` leaves a locked registration, which `prune` keeps.
        if !tokio::fs::try_exists(&path).await? {
            registry::forget(&mirror, dir).await?;
        }
        let mut prune = git_in(&mirror);
        prune.args(["worktree", "prune"]);
        self.exec.succeed(prune).await?;
        let mut command = git_in(&mirror);
        command.args(["worktree", "add", "--quiet"]);
        match base {
            Some(base) => command.args(["-b", branch]).arg(&path).arg(base),
            None => command.arg(&path).arg(branch),
        };
        self.exec.succeed(command).await?;
        self.dir_path(dir).await
    }

    async fn path(&self, dir: &str) -> Result<PathBuf, WorktreeGitError> {
        self.dir_path(dir).await
    }

    async fn is_ancestor(
        &self,
        slug: &str,
        ancestor: &str,
        head: &str,
    ) -> Result<bool, WorktreeGitError> {
        check_sha(ancestor)?;
        check_sha(head)?;
        let mut command = git_in(self.mirror(slug).await?);
        command.args(["merge-base", "--is-ancestor", ancestor, head]);
        self.exec.answer(command).await
    }

    async fn scan_tree(
        &self,
        slug: &str,
        base: &str,
        head: &str,
        max_entries: usize,
    ) -> Result<TreeScan, WorktreeGitError> {
        check_sha(base)?;
        check_sha(head)?;
        let mirror = self.mirror(slug).await?;
        tree::scan(&self.exec, &mirror, base, head, max_entries).await
    }

    async fn changes(
        &self,
        slug: &str,
        base: &str,
        head: &str,
    ) -> Result<Vec<ChangedPath>, WorktreeGitError> {
        check_sha(base)?;
        check_sha(head)?;
        let mut command = git_in(self.mirror(slug).await?);
        // A `.gitmodules` of the role must not hide a changed submodule.
        command.args([
            "diff",
            "--name-status",
            "-M",
            "-z",
            "--no-ext-diff",
            "--ignore-submodules=none",
            base,
            head,
            "--",
        ]);
        diff::read(&self.exec, command).await
    }

    async fn create_bundle(
        &self,
        slug: &str,
        dir: &str,
        branch: &str,
        out: &Path,
    ) -> Result<u64, WorktreeGitError> {
        check_branch(branch)?;
        let path = self.checkout(slug, dir).await?;
        bundle::create(&self.exec, &path, branch, out, self.bundle_max_bytes).await
    }

    async fn read_bundle(
        &self,
        slug: &str,
        dir: &str,
        bundle: &Path,
    ) -> Result<String, WorktreeGitError> {
        let path = self.checkout(slug, dir).await?;
        let mirror = self.mirror_dir(slug);
        let target = bundle::Target {
            mirror: &mirror,
            worktree: &path,
            dir,
        };
        let _incoming = self.incoming.lock().await;
        bundle::read(&self.exec, target, bundle, self.bundle_max_bytes).await
    }

    async fn settle_bundle(
        &self,
        slug: &str,
        dir: &str,
        accepted: bool,
    ) -> Result<(), WorktreeGitError> {
        self.entry(dir)?;
        let mirror = self.mirror(slug).await?;
        let _incoming = self.incoming.lock().await;
        incoming::settle(&mirror, dir, accepted).await
    }

    async fn fast_forward(&self, slug: &str, dir: &str, sha: &str) -> Result<(), WorktreeGitError> {
        check_sha(sha)?;
        let path = self.checkout(slug, dir).await?;
        bundle::fast_forward(&self.exec, &path, sha).await
    }

    async fn run_ids(&self) -> Result<Vec<RunId>, WorktreeGitError> {
        let mut entries = match tokio::fs::read_dir(&self.root).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut runs = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            runs.extend(entry.file_name().to_str().and_then(run_of_worktree_dir));
        }
        runs.sort_unstable_by_key(RunId::as_uuid);
        runs.dedup();
        Ok(runs)
    }

    async fn remove(&self, slug: Option<&str>, dir: &str) -> Result<bool, WorktreeGitError> {
        let path = self.entry(dir)?;
        let mirror = match slug {
            Some(slug) if tokio::fs::try_exists(self.mirror_dir(slug)).await? => {
                Some(self.mirror(slug).await?)
            }
            _ => None,
        };
        let present = match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) => Some(meta),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if let (Some(meta), Some(mirror)) = (&present, &mirror)
            && meta.is_dir()
        {
            let mut command = git_in(mirror);
            command.args(["worktree", "remove", "--force"]).arg(&path);
            // A directory that git does not know is deleted below.
            self.exec.run(command).await?;
        }
        // Neither call follows a symlink.
        match tokio::fs::symlink_metadata(&path).await {
            Ok(meta) if meta.is_dir() => tokio::fs::remove_dir_all(&path).await?,
            Ok(_) => tokio::fs::remove_file(&path).await?,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if let Some(mirror) = &mirror {
            registry::forget(mirror, dir).await?;
            let mut command = git_in(mirror);
            command.args(["worktree", "prune"]);
            self.exec.succeed(command).await?;
        }
        Ok(present.is_some())
    }

    fn mirror_dir(&self, slug: &str) -> PathBuf {
        self.cache.join(format!("{slug}.git"))
    }
}
