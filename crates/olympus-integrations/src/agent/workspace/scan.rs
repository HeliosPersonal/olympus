//! What the files of a result may be: no link to a repository, no known secret, a bounded size.

use std::path::Path;

use olympus_app::agent::ports::WorkspaceError;
use olympus_domain::redact::SecretRegistry;

use super::GitJobWorkspace;

const GITLINK: &str = "160000";

fn rejected(what: &str) -> WorkspaceError {
    WorkspaceError::Rejected(what.to_owned())
}

fn unreadable() -> WorkspaceError {
    WorkspaceError::Git("unreadable diff".to_owned())
}

impl GitJobWorkspace {
    /// Refuses a new gitlink, too much content and a registered value in an added or changed
    /// path or blob.
    pub(super) async fn scan(
        &self,
        git_dir: &Path,
        from: &str,
        to: &str,
        registry: &SecretRegistry,
    ) -> Result<(), WorkspaceError> {
        let mut diff = self.git_in(git_dir);
        diff.args(["diff-tree", "-r", "-z", "--no-renames", "--no-commit-id"])
            .args([from, to]);
        let listing = self.succeed(diff).await?;
        let mut blobs = Vec::new();
        // `:<old mode> <new mode> <old id> <new id> <status>\0<path>\0`, repeated.
        let mut fields = listing.split(|byte| *byte == 0);
        while let (Some(meta), Some(path)) = (fields.next(), fields.next()) {
            let meta = String::from_utf8_lossy(meta);
            let mut words = meta.split(' ').skip(1);
            let (Some(mode), Some(_), Some(id)) = (words.next(), words.next(), words.next()) else {
                return Err(unreadable());
            };
            if mode == "000000" {
                continue;
            }
            if registry.found_in(path) {
                return Err(rejected("a path holds a secret"));
            }
            if mode == GITLINK {
                return Err(rejected("the result adds a gitlink"));
            }
            blobs.push(id.to_owned());
        }
        self.check_sizes(git_dir, &blobs).await?;
        for id in &blobs {
            let mut blob = self.git_in(git_dir);
            blob.args(["cat-file", "blob", id]);
            if registry.found_in(&self.succeed(blob).await?) {
                return Err(rejected("a file holds a secret"));
            }
        }
        Ok(())
    }

    /// Reads the sizes only, so that no content over the limits is ever held.
    async fn check_sizes(&self, git_dir: &Path, blobs: &[String]) -> Result<(), WorkspaceError> {
        // From a file, because a pipe could fill up while git writes its answers.
        let ids = git_dir.join("changed-blobs");
        tokio::fs::write(&ids, format!("{}\n", blobs.join("\n"))).await?;
        let mut check = self.git_in(git_dir);
        check
            .args(["cat-file", "--batch-check=%(objectsize)"])
            .stdin(tokio::fs::File::open(&ids).await?.into_std().await);
        let sizes = self.succeed(check).await?;
        let sizes = String::from_utf8_lossy(&sizes);
        let mut total: u64 = 0;
        let mut lines = sizes.lines();
        for _ in blobs {
            let size = lines.next().and_then(|line| line.parse::<u64>().ok());
            let size = size.ok_or_else(unreadable)?;
            if size > self.max_blob_bytes {
                return Err(WorkspaceError::TooLarge("a changed file".to_owned()));
            }
            total = total.saturating_add(size);
        }
        if total > self.max_changed_bytes {
            return Err(WorkspaceError::TooLarge("the changed files".to_owned()));
        }
        Ok(())
    }
}
