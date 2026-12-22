//! Reads a pinned revision of a local repository with `git cat-file`.

use std::{
    path::PathBuf,
    process::{Output, Stdio},
    sync::{Mutex, PoisonError},
};

use async_trait::async_trait;
use olympus_app::workflow::repo::{RepoError, RepoReader};
use olympus_domain::workflow::context_pack::PathFact;
use tokio::process::Command;

/// Read-only [`RepoReader`] over a bare repository or a `.git` directory.
pub struct GitRepoReader {
    git_dir: PathBuf,
    invoked: Mutex<Vec<String>>,
}

impl GitRepoReader {
    pub fn new(git_dir: PathBuf) -> Self {
        Self {
            git_dir,
            invoked: Mutex::new(Vec::new()),
        }
    }

    /// Subcommand names run so far.
    pub fn invoked(&self) -> Vec<String> {
        self.invoked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn cat_file(&self, mode: &str, object: &str) -> Result<Output, RepoError> {
        let subcommand = "cat-file";
        self.invoked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(subcommand.to_owned());
        Ok(Command::new("git")
            .arg("--git-dir")
            .arg(&self.git_dir)
            .args(["--no-pager", "-c", "core.hooksPath=/dev/null"])
            .args(["-c", "core.quotePath=false"])
            .args([subcommand, mode, object])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await?)
    }

    /// The content of an object that is known to exist.
    async fn content(&self, object: &str) -> Result<Vec<u8>, RepoError> {
        let output = self.cat_file("-p", object).await?;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr);
            return Err(RepoError::Git(message.trim().to_owned()));
        }
        Ok(output.stdout)
    }

    /// Whether the entry of a blob in its directory has a regular file mode, not a symlink's.
    async fn is_regular(&self, rev: &str, path: &str) -> Result<bool, RepoError> {
        let (tree, name) = match path.rsplit_once('/') {
            Some((parent, name)) => (format!("{rev}:{parent}"), name),
            None => (format!("{rev}^{{tree}}"), path),
        };
        let listing = self.content(&tree).await?;
        // Each line is `<mode> <type> <id>\t<name>`.
        let entry = listing
            .split(|byte| *byte == b'\n')
            .find(|line| line.splitn(2, |byte| *byte == b'\t').nth(1) == Some(name.as_bytes()))
            .ok_or_else(|| RepoError::Git(format!("no tree entry for {path:?}")))?;
        Ok(entry.starts_with(b"100644 ") || entry.starts_with(b"100755 "))
    }
}

/// Newlines, plus one when the last line has none.
fn count_lines(content: &[u8]) -> Result<u32, RepoError> {
    let newlines = content.iter().filter(|byte| **byte == b'\n').count();
    let unterminated = content.last().is_some_and(|byte| *byte != b'\n');
    u32::try_from(newlines + usize::from(unterminated))
        .map_err(|_| RepoError::Git("the file has too many lines".to_owned()))
}

#[async_trait]
impl RepoReader for GitRepoReader {
    async fn has_commit(&self, rev: &str) -> Result<bool, RepoError> {
        let output = self.cat_file("-e", &format!("{rev}^{{commit}}")).await?;
        Ok(output.status.success())
    }

    async fn path_fact(&self, rev: &str, path: &str) -> Result<PathFact, RepoError> {
        let object = format!("{rev}:{path}");
        let kind = self.cat_file("-t", &object).await?;
        if !kind.status.success() {
            return Ok(PathFact::Absent);
        }
        if kind.stdout.trim_ascii() != b"blob" || !self.is_regular(rev, path).await? {
            return Ok(PathFact::NotAFile);
        }
        let lines = count_lines(&self.content(&object).await?)?;
        Ok(PathFact::File { lines })
    }
}
