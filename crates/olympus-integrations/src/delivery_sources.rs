//! What the agent steps read from the mirrors: the repository, a bundle of one commit, scratch
//! files and the facts of a transcript.

use std::{
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use olympus_app::{
    agent::ports::InstructionSource,
    delivery::ports::{RunSources, TranscriptFacts},
    workflow::repo::RepoReader,
    worktrees::ports::WorktreeGitError,
};
use olympus_domain::project::is_valid_slug;
use tokio::{io::AsyncReadExt, process::Command};
use uuid::Uuid;

use crate::{
    agent::parse_stream,
    command::{GitGroup, git_in, stderr},
    git::GitRepoReader,
};

const TIME_LIMIT: Duration = Duration::from_secs(600);
/// No role or integration branch has this form, and nothing pushes or lists these refs.
const BUNDLE_REFS: &str = "refs/heads/olympus/bundle/";
/// The most bytes of objects that are read to scan what a push sends.
const MAX_PUSHED_BYTES: u64 = 256 * 1024 * 1024;
/// The largest bundle of one commit that is handed to a Job.
const MAX_BUNDLE_BYTES: u64 = 200 * 1024 * 1024;
/// The most bytes of the object names and paths of a push.
const MAX_LISTING_BYTES: u64 = 64 * 1024 * 1024;

/// [`RunSources`] over the mirrors under `mirror_root`.
pub struct GitRunSources {
    mirror_root: PathBuf,
    scratch_root: PathBuf,
    max_bundle_bytes: u64,
    max_listing_bytes: u64,
}

impl GitRunSources {
    pub fn new(mirror_root: PathBuf, scratch_root: PathBuf) -> Self {
        Self {
            mirror_root,
            scratch_root,
            max_bundle_bytes: MAX_BUNDLE_BYTES,
            max_listing_bytes: MAX_LISTING_BYTES,
        }
    }

    /// Replaces the bundle and listing limits, for tests.
    #[must_use]
    pub fn with_limits(mut self, max_bundle_bytes: u64, max_listing_bytes: u64) -> Self {
        self.max_bundle_bytes = max_bundle_bytes;
        self.max_listing_bytes = max_listing_bytes;
        self
    }

    fn mirror(&self, slug: &str) -> PathBuf {
        self.mirror_root.join(format!("{slug}.git"))
    }
}

async fn succeed(command: Command) -> Result<Output, WorktreeGitError> {
    let output = tokio::time::timeout(TIME_LIMIT, crate::command::output(command))
        .await
        .map_err(|_| WorktreeGitError::Timeout)??;
    if !output.status.success() {
        return Err(WorktreeGitError::Git(stderr(&output)));
    }
    Ok(output)
}

/// The output of a command that succeeds, unless it is longer than `limit`.
async fn bounded(mut command: Command, limit: u64) -> Result<Vec<u8>, WorktreeGitError> {
    let read = async {
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut group = GitGroup::new(&child);
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| WorktreeGitError::Git("git has no output pipe".to_owned()))?;
        let mut content = Vec::new();
        // One byte more than the limit, so that going over it is visible.
        stdout
            .take(limit.saturating_add(1))
            .read_to_end(&mut content)
            .await?;
        let length = content.len() as u64;
        if length > limit {
            // The group is killed on drop.
            return Err(WorktreeGitError::BundleTooLarge(length));
        }
        let status = child.wait().await?;
        group.disarm();
        if !status.success() {
            return Err(WorktreeGitError::Git(format!("git ended with {status}")));
        }
        Ok(content)
    };
    tokio::time::timeout(TIME_LIMIT, read)
        .await
        .map_err(|_| WorktreeGitError::Timeout)?
}

/// The bytes of a file, after its size is known to be within the limit.
async fn read_within(path: &Path, limit: u64) -> Result<Vec<u8>, WorktreeGitError> {
    let size = tokio::fs::metadata(path).await?.len();
    if size > limit {
        return Err(WorktreeGitError::BundleTooLarge(size));
    }
    Ok(tokio::fs::read(path).await?)
}

/// The objects named in the file `asked`, after their sizes are known to be within the limit.
async fn read_objects(mirror: &Path, asked: &Path) -> Result<Vec<u8>, WorktreeGitError> {
    let batch = async |format: &str| {
        let mut command = git_in(mirror);
        command
            .args(["cat-file", format])
            .stdin(tokio::fs::File::open(asked).await?.into_std().await);
        Ok::<_, WorktreeGitError>(succeed(command).await?.stdout)
    };
    let sizes = batch("--batch-check=%(objectsize)").await?;
    let mut total: u64 = 0;
    for line in String::from_utf8_lossy(&sizes).lines() {
        let size = line
            .parse::<u64>()
            .map_err(|_| WorktreeGitError::Git("an object has no size".to_owned()))?;
        total = total.saturating_add(size);
    }
    if total > MAX_PUSHED_BYTES {
        return Err(WorktreeGitError::BundleTooLarge(total));
    }
    batch("--batch").await
}

fn is_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[async_trait]
impl RunSources for GitRunSources {
    fn repo(&self, slug: &str) -> (Arc<dyn RepoReader>, Arc<dyn InstructionSource>) {
        let reader = Arc::new(GitRepoReader::new(self.mirror(slug)));
        (reader.clone(), reader)
    }

    async fn commit_bundle(
        &self,
        slug: &str,
        commit_sha: &str,
    ) -> Result<Vec<u8>, WorktreeGitError> {
        if !is_valid_slug(slug) || !is_sha(commit_sha) {
            return Err(WorktreeGitError::Git(
                "invalid project slug or commit id".to_owned(),
            ));
        }
        let mirror = self.mirror(slug);
        let id = Uuid::now_v7();
        let reference = format!("{BUNDLE_REFS}{commit_sha}-{id}");
        let out = std::path::absolute(self.scratch_path(&format!("{id}.bundle")))?;
        // A bundle of a ref outside `refs/heads` would clone empty.
        let mut create_ref = git_in(&mirror);
        create_ref.args(["update-ref", &reference, commit_sha]);
        succeed(create_ref).await?;
        let mut bundle = git_in(&mirror);
        bundle
            .args(["bundle", "create", "--quiet"])
            .arg(&out)
            .arg(&reference);
        let bundled = succeed(bundle).await;
        let mut delete_ref = git_in(&mirror);
        delete_ref.args(["update-ref", "-d", &reference]);
        // A ref left behind is harmless, so its removal does not fail the call.
        if let Err(cause) = succeed(delete_ref).await {
            tracing::warn!(%cause, "a bundle ref was not removed");
        }
        let bytes = match bundled {
            Ok(_) => read_within(&out, self.max_bundle_bytes).await,
            Err(cause) => Err(cause),
        };
        self.remove_scratch(&out).await;
        bytes
    }

    /// The paths and the objects that `git rev-list` picks for a push of `base..head`.
    async fn pushed_content(
        &self,
        slug: &str,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<u8>, WorktreeGitError> {
        if !is_valid_slug(slug) || !is_sha(base_sha) || !is_sha(head_sha) {
            return Err(WorktreeGitError::Git(
                "invalid project slug or commit id".to_owned(),
            ));
        }
        let mirror = self.mirror(slug);
        let mut list = git_in(&mirror);
        let range = format!("{base_sha}..{head_sha}");
        list.args(["rev-list", "--objects", &range, "--"]);
        let mut content = bounded(list, self.max_listing_bytes).await?;
        let ids: Vec<u8> = content
            .split(|byte| *byte == b'\n')
            .filter_map(|line| line.get(..40))
            .flat_map(|id| [id, b"\n"].concat())
            .collect();
        // From a file, because a pipe could fill up while git writes its answers.
        let asked = self.scratch_path(&format!("{}.objects", Uuid::now_v7()));
        self.write_scratch(&asked, &ids).await?;
        let objects = read_objects(&mirror, &asked).await;
        self.remove_scratch(&asked).await;
        content.extend(objects?);
        Ok(content)
    }

    /// Every use of a scratch file starts here, so the directory is made here: `git` writes
    /// some of them itself.
    fn scratch_path(&self, name: &str) -> PathBuf {
        // A directory that cannot be made fails the use of the path, which reports it.
        if let Err(cause) = std::fs::create_dir_all(&self.scratch_root) {
            tracing::warn!(%cause, "the scratch directory was not created");
        }
        self.scratch_root.join(name)
    }

    async fn read_scratch(&self, path: &Path) -> Result<Vec<u8>, WorktreeGitError> {
        Ok(tokio::fs::read(path).await?)
    }

    async fn write_scratch(&self, path: &Path, bytes: &[u8]) -> Result<(), WorktreeGitError> {
        tokio::fs::create_dir_all(&self.scratch_root).await?;
        Ok(tokio::fs::write(path, bytes).await?)
    }

    async fn remove_scratch(&self, path: &Path) {
        match tokio::fs::remove_file(path).await {
            Err(cause) if cause.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%cause, "a scratch file was not removed");
            }
            _ => {}
        }
    }

    fn transcript(
        &self,
        lines: &[String],
        requested_model: &str,
        now: DateTime<Utc>,
    ) -> TranscriptFacts {
        let run = parse_stream(lines, "", Some(0), requested_model, now);
        TranscriptFacts {
            turns: run.turns,
            usage: run.usage,
            resolved_model: run.resolved_model,
            malformed_lines: run.malformed_lines,
        }
    }
}
