//! Reads a pinned revision of a local repository with `git cat-file`.

use std::{
    path::PathBuf,
    process::{Output, Stdio},
    sync::{Mutex, PoisonError},
};

use async_trait::async_trait;
use olympus_app::{
    agent::ports::InstructionSource,
    workflow::repo::{RepoError, RepoReader},
};
use olympus_domain::{agent_contract::AgentsMd, workflow::context_pack::PathFact};
use tokio::process::Command;

/// A larger blob is not read into memory and counts as not a readable file.
const MAX_BLOB_BYTES: u64 = 8 * 1024 * 1024;

const INSTRUCTIONS_FILE: &str = "AGENTS.md";
const MAX_INSTRUCTIONS_BYTES: u64 = 200_000;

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
        self.run("cat-file", &[mode, object]).await
    }

    async fn run(&self, subcommand: &str, args: &[&str]) -> Result<Output, RepoError> {
        self.invoked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(subcommand.to_owned());
        Ok(Command::new("git")
            .arg("--git-dir")
            .arg(&self.git_dir)
            .args(["--no-pager", "-c", "core.hooksPath=/dev/null"])
            .arg(subcommand)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            // Replace refs would change the pinned revision; a lazy fetch would write.
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await?)
    }

    /// The content of an object that is known to exist.
    async fn content(&self, mode: &str, object: &str) -> Result<Vec<u8>, RepoError> {
        let output = self.cat_file(mode, object).await?;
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
        // The raw tree: `cat-file -p` would quote unusual names.
        let listing = self.content("tree", &tree).await?;
        let mode = entry_mode(&listing, rev.len() / 2, name.as_bytes())
            .ok_or_else(|| RepoError::Git(format!("no tree entry for {path:?}")))?;
        Ok(matches!(mode, b"100644" | b"100755"))
    }

    async fn size(&self, object: &str) -> Result<u64, RepoError> {
        let output = self.content("-s", object).await?;
        String::from_utf8_lossy(&output)
            .trim()
            .parse()
            .map_err(|_| RepoError::Git("git printed no object size".to_owned()))
    }
}

/// The mode of `name` in a raw tree of `<mode> <name>\0<binary id>` entries.
fn entry_mode<'a>(mut tree: &'a [u8], id_len: usize, name: &[u8]) -> Option<&'a [u8]> {
    while let Some(end) = tree.iter().position(|byte| *byte == 0) {
        let (header, rest) = tree.split_at(end);
        let space = header.iter().position(|byte| *byte == b' ')?;
        if &header[space + 1..] == name {
            return Some(&header[..space]);
        }
        tree = rest.get(1 + id_len..)?;
    }
    None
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
        // A tree path has no such segments, and git answers them inconsistently.
        if path.split('/').any(|segment| matches!(segment, "" | ".")) {
            return Ok(PathFact::Absent);
        }
        let object = format!("{rev}:{path}");
        let kind = self.cat_file("-t", &object).await?;
        if !kind.status.success() {
            return Ok(PathFact::Absent);
        }
        if kind.stdout.trim_ascii() != b"blob" || !self.is_regular(rev, path).await? {
            return Ok(PathFact::NotAFile);
        }
        if self.size(&object).await? > MAX_BLOB_BYTES {
            return Ok(PathFact::NotAFile);
        }
        let lines = count_lines(&self.content("-p", &object).await?)?;
        Ok(PathFact::File { lines })
    }
}

#[async_trait]
impl InstructionSource for GitRepoReader {
    async fn agents_md(&self, revision: &str) -> Result<Option<AgentsMd>, RepoError> {
        let listing = self
            .run(
                "ls-tree",
                &[
                    "--full-tree",
                    "--end-of-options",
                    revision,
                    INSTRUCTIONS_FILE,
                ],
            )
            .await?;
        if !listing.status.success() {
            let message = String::from_utf8_lossy(&listing.stderr);
            return Err(RepoError::Git(message.trim().to_owned()));
        }
        // `<mode> <type> <id>\t<path>`, or nothing when the path is absent.
        let entry = String::from_utf8_lossy(&listing.stdout);
        let mut fields = entry.split_whitespace();
        let (Some(mode), Some(_), Some(blob_sha)) = (fields.next(), fields.next(), fields.next())
        else {
            return Ok(None);
        };
        if !matches!(mode, "100644" | "100755") {
            return Err(RepoError::Git("AGENTS.md is not a regular file".to_owned()));
        }
        if self.size(blob_sha).await? > MAX_INSTRUCTIONS_BYTES {
            return Err(RepoError::Git("AGENTS.md is over 200000 bytes".to_owned()));
        }
        let content = String::from_utf8(self.content("-p", blob_sha).await?)
            .map_err(|_| RepoError::Git("AGENTS.md is not UTF-8".to_owned()))?;
        Ok(Some(AgentsMd {
            blob_sha: blob_sha.to_owned(),
            content,
        }))
    }
}
