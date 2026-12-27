//! The packs of bundles that are not accepted yet. A new pack is marked with the role directory
//! before it enters the mirror, so that the pack of a refused or forgotten bundle can be removed.
//! Each directory has its own marker, so a pack stays while one of them may still accept it.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
};

use olympus_app::worktrees::ports::WorktreeGitError;
use tokio::fs::File;

use super::{
    bundle::{accept, bad},
    exec::Exec,
};
use crate::command::{git_in, stdout};

const MARKER: &str = "olympus-incoming";
/// Where packs are indexed, outside `objects/`.
const SCRATCH: &str = "olympus-incoming";

fn packs(mirror: &Path) -> PathBuf {
    mirror.join("objects/pack")
}

async fn remove_file(path: &Path) -> Result<(), WorktreeGitError> {
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

async fn clear(scratch: &Path) -> Result<(), WorktreeGitError> {
    match tokio::fs::remove_dir_all(scratch).await {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// The pack of a marker named `pack-<hash>.<dir>.olympus-incoming`, and its directory.
fn marked(marker: &Path) -> Option<(&str, &str)> {
    let name = marker.file_name()?.to_str()?;
    name.strip_suffix(MARKER)?
        .strip_suffix('.')?
        .split_once('.')
}

/// The marker files of the mirror.
async fn markers(mirror: &Path) -> Result<Vec<PathBuf>, WorktreeGitError> {
    let mut entries = match tokio::fs::read_dir(packs(mirror)).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut found = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        if marked(&path).is_some() {
            found.push(path);
        }
    }
    Ok(found)
}

async fn is_marked(mirror: &Path, stem: &str) -> Result<bool, WorktreeGitError> {
    let found = markers(mirror).await?;
    Ok(found
        .iter()
        .any(|marker| marked(marker).is_some_and(|(pack, _)| pack == stem)))
}

/// Indexes the pack of a bundle and moves it into the mirror, marked for `dir`. A pack that the
/// mirror already has and that no directory marks is left as it is and is not marked.
pub(super) async fn receive(
    exec: &Exec,
    mirror: &Path,
    dir: &str,
    pack: File,
) -> Result<(), WorktreeGitError> {
    let scratch = std::path::absolute(mirror.join(SCRATCH).join(dir))?;
    clear(&scratch).await?;
    tokio::fs::create_dir_all(&scratch).await?;
    let received = index_and_keep(exec, mirror, dir, &scratch, pack).await;
    let cleared = clear(&scratch).await;
    received.and(cleared)
}

async fn index_and_keep(
    exec: &Exec,
    mirror: &Path,
    dir: &str,
    scratch: &Path,
    pack: File,
) -> Result<(), WorktreeGitError> {
    let indexed = scratch.join("incoming.pack");
    // Some versions of `git fetch` do not check the objects of a bundle, so the pack is
    // indexed here: `--strict` checks every object and its links before it is kept.
    let mut index = git_in(mirror);
    index
        .args(["index-pack", "--strict", "--fix-thin", "--stdin"])
        .arg(&indexed)
        .stdin(Stdio::from(pack.into_std().await));
    let printed = stdout(&accept(exec, index).await?);
    let hash = printed
        .split_whitespace()
        .last()
        .filter(|hash| hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| bad("the pack has no name"))?;
    let stem = format!("pack-{hash}");
    let kept = packs(mirror).join(format!("{stem}.pack"));
    if tokio::fs::try_exists(&kept).await? && !is_marked(mirror, &stem).await? {
        return Ok(());
    }
    tokio::fs::create_dir_all(packs(mirror)).await?;
    tokio::fs::write(packs(mirror).join(format!("{stem}.{dir}.{MARKER}")), "").await?;
    // The index goes last: without it `git` does not read the pack.
    for extension in ["pack", "rev", "idx"] {
        let from = indexed.with_extension(extension);
        if extension != "rev" || tokio::fs::try_exists(&from).await? {
            tokio::fs::rename(from, kept.with_extension(extension)).await?;
        }
    }
    Ok(())
}

/// Keeps the packs that are marked for `dir`, or removes those that no other directory marks.
pub(super) async fn settle(
    mirror: &Path,
    dir: &str,
    accepted: bool,
) -> Result<(), WorktreeGitError> {
    let found = markers(mirror).await?;
    let own = found
        .iter()
        .filter_map(|marker| marked(marker).filter(|(_, owner)| *owner == dir));
    for (stem, _) in own {
        if accepted {
            // An accepted pack stays for every directory that marks it.
            for marker in &found {
                if marked(marker).is_some_and(|(pack, _)| pack == stem) {
                    remove_file(marker).await?;
                }
            }
            continue;
        }
        remove_file(&packs(mirror).join(format!("{stem}.{dir}.{MARKER}"))).await?;
        if !is_marked(mirror, stem).await? {
            for extension in ["idx", "pack", "rev"] {
                remove_file(&packs(mirror).join(format!("{stem}.{extension}"))).await?;
            }
        }
    }
    Ok(())
}
