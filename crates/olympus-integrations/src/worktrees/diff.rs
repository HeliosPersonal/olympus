//! Parses `git diff --name-status -z`.

use olympus_app::worktrees::ports::WorktreeGitError;
use olympus_domain::workflow::scope::ChangedPath;

pub(super) fn parse(output: &[u8]) -> Result<Vec<ChangedPath>, WorktreeGitError> {
    let mut fields = output
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty());
    let mut changed = Vec::new();
    while let Some(status) = fields.next() {
        let status = status.first().map(|byte| char::from(*byte));
        let status = status.ok_or_else(malformed)?;
        let first = text(fields.next())?;
        // A rename or copy lists the source before the destination.
        let (path, old_path) = if matches!(status, 'R' | 'C') {
            (text(fields.next())?, Some(first))
        } else {
            (first, None)
        };
        changed.push(ChangedPath {
            status,
            path,
            old_path,
        });
    }
    Ok(changed)
}

fn text(field: Option<&[u8]>) -> Result<String, WorktreeGitError> {
    String::from_utf8(field.ok_or_else(malformed)?.to_vec())
        .map_err(|_| WorktreeGitError::Git("a changed path is not UTF-8".to_owned()))
}

fn malformed() -> WorktreeGitError {
    WorktreeGitError::Git("git printed a malformed diff".to_owned())
}
