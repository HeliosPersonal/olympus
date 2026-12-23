//! What the agent steps read from the mirrors: the repository, a bundle of one commit, scratch
//! files and the facts of a transcript.

use std::{
    path::{Path, PathBuf},
    process::Output,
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
use tokio::process::Command;
use uuid::Uuid;

use crate::{
    agent::parse_stream,
    command::{git_in, stderr},
    git::GitRepoReader,
};

const TIME_LIMIT: Duration = Duration::from_secs(600);
/// No role or integration branch has this form, and nothing pushes or lists these refs.
const BUNDLE_REFS: &str = "refs/heads/olympus/bundle/";

/// [`RunSources`] over the mirrors under `mirror_root`.
pub struct GitRunSources {
    mirror_root: PathBuf,
    scratch_root: PathBuf,
}

impl GitRunSources {
    pub fn new(mirror_root: PathBuf, scratch_root: PathBuf) -> Self {
        Self {
            mirror_root,
            scratch_root,
        }
    }

    fn mirror(&self, slug: &str) -> PathBuf {
        self.mirror_root.join(format!("{slug}.git"))
    }
}

async fn succeed(mut command: Command) -> Result<Output, WorktreeGitError> {
    let output = tokio::time::timeout(TIME_LIMIT, command.output())
        .await
        .map_err(|_| WorktreeGitError::Timeout)??;
    if !output.status.success() {
        return Err(WorktreeGitError::Git(stderr(&output)));
    }
    Ok(output)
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
            Ok(_) => tokio::fs::read(&out).await.map_err(WorktreeGitError::from),
            Err(cause) => Err(cause),
        };
        self.remove_scratch(&out).await;
        bytes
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
