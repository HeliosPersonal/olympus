//! Measures the tree of a head before `git` compares it with its base as a whole.

use std::{collections::HashMap, path::Path};

use olympus_app::worktrees::ports::{TreeScan, WorktreeGitError};
use tokio::process::Command;

use super::exec::{Exec, Listing};
use crate::command::git_in;

const SYMLINK: &[u8] = b"120000";
const GITLINK: &[u8] = b"160000";

struct Entry {
    mode: Vec<u8>,
    id: Vec<u8>,
    /// Zero for anything that is not a blob.
    size: u64,
}

/// Every entry of a tree, the trees included, so that empty trees are counted too.
fn ls_tree(mirror: &Path, rev: &str) -> Command {
    let mut command = git_in(mirror);
    command.args(["ls-tree", "-r", "-t", "-l", "-z", "--full-tree", rev]);
    command
}

/// Splits `<mode> <type> <id> <size>\t<path>`.
fn parse(field: &[u8]) -> Result<(&[u8], Entry), WorktreeGitError> {
    let malformed = || WorktreeGitError::Git("git printed a malformed tree".to_owned());
    let tab = field.iter().position(|byte| *byte == b'\t');
    let (header, path) = field.split_at(tab.ok_or_else(malformed)?);
    let mut parts = header
        .split(|byte| *byte == b' ')
        .filter(|part| !part.is_empty());
    let (mode, _, id, size) = (parts.next(), parts.next(), parts.next(), parts.next());
    let size = std::str::from_utf8(size.ok_or_else(malformed)?)
        .ok()
        .map(|size| size.parse().unwrap_or(0));
    Ok((
        &path[1..],
        Entry {
            mode: mode.ok_or_else(malformed)?.to_vec(),
            id: id.ok_or_else(malformed)?.to_vec(),
            size: size.ok_or_else(malformed)?,
        },
    ))
}

pub(super) async fn scan(
    exec: &Exec,
    mirror: &Path,
    base: &str,
    head: &str,
    max_entries: usize,
) -> Result<TreeScan, WorktreeGitError> {
    let mut entries = 0;
    let mut changed: HashMap<Vec<u8>, Entry> = HashMap::new();
    let listing = exec
        .listing(ls_tree(mirror, head), |field| {
            entries += 1;
            if entries > max_entries {
                return Ok(false);
            }
            let (path, entry) = parse(field)?;
            changed.insert(path.to_vec(), entry);
            Ok(true)
        })
        .await?;
    if listing == Listing::Stopped {
        // Too many entries, or too many bytes of names.
        return Ok(TreeScan {
            entries: max_entries.saturating_add(1),
            inflated_bytes: 0,
            changed_links: Vec::new(),
        });
    }
    // What stays after removing the unchanged entries of the base was added or changed.
    let base_listing = exec
        .listing(ls_tree(mirror, base), |field| {
            let (path, old) = parse(field)?;
            if changed
                .get(path)
                .is_some_and(|new| new.mode == old.mode && new.id == old.id)
            {
                changed.remove(path);
            }
            Ok(true)
        })
        .await?;
    if base_listing == Listing::Stopped {
        return Err(WorktreeGitError::Git(
            "the base tree is too large to list".to_owned(),
        ));
    }
    let inflated_bytes = changed
        .values()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    let mut changed_links: Vec<String> = changed
        .iter()
        .filter(|(_, entry)| entry.mode == SYMLINK || entry.mode == GITLINK)
        .map(|(path, _)| String::from_utf8_lossy(path).into_owned())
        .collect();
    changed_links.sort();
    Ok(TreeScan {
        entries,
        inflated_bytes,
        changed_links,
    })
}
