//! Reads `git diff --name-status -z`.

use olympus_app::worktrees::ports::WorktreeGitError;
use olympus_domain::workflow::scope::ChangedPath;
use tokio::process::Command;

use super::exec::{Exec, Listing};

/// The fields of one entry that have been read so far.
#[derive(Default)]
struct Pending {
    status: Option<char>,
    source: Option<String>,
}

pub(super) async fn read(
    exec: &Exec,
    command: Command,
) -> Result<Vec<ChangedPath>, WorktreeGitError> {
    let mut changed = Vec::new();
    let mut pending = Pending::default();
    let listing = exec
        .listing(command, |field| {
            let Some(status) = pending.status else {
                let status = field.first().ok_or_else(malformed)?;
                pending.status = Some(char::from(*status));
                return Ok(true);
            };
            let path = String::from_utf8(field.to_vec())
                .map_err(|_| WorktreeGitError::Git("a changed path is not UTF-8".to_owned()))?;
            // A rename or copy lists the source before the destination.
            if matches!(status, 'R' | 'C') && pending.source.is_none() {
                pending.source = Some(path);
                return Ok(true);
            }
            changed.push(ChangedPath {
                status,
                path,
                old_path: pending.source.take(),
            });
            pending.status = None;
            Ok(true)
        })
        .await?;
    if listing == Listing::Stopped {
        return Err(WorktreeGitError::Git("the diff is too large".to_owned()));
    }
    if pending.status.is_some() {
        return Err(malformed());
    }
    Ok(changed)
}

fn malformed() -> WorktreeGitError {
    WorktreeGitError::Git("git printed a malformed diff".to_owned())
}
