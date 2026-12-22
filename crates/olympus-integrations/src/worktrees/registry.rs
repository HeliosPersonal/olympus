//! The registrations of the worktrees inside a mirror.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use olympus_app::worktrees::ports::WorktreeGitError;

/// The administrative directory in the mirror that `path` is the worktree of, or `None` when the
/// directory is anything else.
pub(super) async fn admin_dir(
    mirror: &Path,
    path: &Path,
) -> Result<Option<PathBuf>, WorktreeGitError> {
    let link = path.join(".git");
    let Some(content) = read_link_file(&link).await? else {
        return Ok(None);
    };
    let Some(target) = content.strip_prefix("gitdir: ") else {
        return Ok(None);
    };
    let Some(admin) = canonical(Path::new(target.trim_end())).await? else {
        return Ok(None);
    };
    let Some(worktrees) = canonical(&mirror.join("worktrees")).await? else {
        return Ok(None);
    };
    // The mirror must point back, so that a copied `.git` file is not accepted.
    let Some(back) = read_link_file(&admin.join("gitdir")).await? else {
        return Ok(None);
    };
    let back = canonical(Path::new(back.trim_end())).await?;
    let linked = admin.parent() == Some(worktrees.as_path()) && back == canonical(&link).await?;
    Ok(linked.then_some(admin))
}

/// Deletes every registration of the worktree directory named `dir`, locked or not. A killed
/// `worktree add` leaves one that `git` neither prunes nor removes, and that may not yet say
/// which directory it belongs to.
pub(super) async fn forget(mirror: &Path, dir: &str) -> Result<(), WorktreeGitError> {
    let mut entries = match tokio::fs::read_dir(mirror.join("worktrees")).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        // `git` appends digits when the name is in use.
        let named_after = name
            .to_str()
            .and_then(|name| name.strip_prefix(dir))
            .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()));
        if !named_after {
            continue;
        }
        // Keeps the registration of a worktree that is still there.
        let back = read_link_file(&entry.path().join("gitdir")).await?;
        let present = match back {
            Some(back) => tokio::fs::try_exists(back.trim_end()).await?,
            None => false,
        };
        if !present {
            tokio::fs::remove_dir_all(entry.path()).await?;
        }
    }
    Ok(())
}

/// The text of a small regular file, `None` for anything else.
async fn read_link_file(path: &Path) -> Result<Option<String>, WorktreeGitError> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(meta) if meta.is_file() && meta.len() <= 8 * 1024 => {
            Ok(Some(tokio::fs::read_to_string(path).await?))
        }
        Ok(_) => Ok(None),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

async fn canonical(path: &Path) -> Result<Option<PathBuf>, WorktreeGitError> {
    match tokio::fs::canonicalize(path).await {
        Ok(path) => Ok(Some(path)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
