//! Names of the branch and the worktree directory that a role owns in a run.

use super::roles::Role;
use crate::ids::RunId;

const MAX_KEY_CHARS: usize = 40;

fn owns_a_branch(role: Role) -> bool {
    matches!(role, Role::Developer | Role::Qa)
}

/// `olympus/<task key>-<run suffix>-<role>`. `None` for a role without a branch, or a task key
/// without any of `a-z` and `0-9`.
pub fn branch_name(task_key: &str, run: RunId, role: Role) -> Option<String> {
    let key: String = task_key
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            lower @ ('a'..='z' | '0'..='9') => lower,
            _ => '-',
        })
        .take(MAX_KEY_CHARS)
        .collect();
    if !owns_a_branch(role) || key.bytes().all(|byte| byte == b'-') {
        return None;
    }
    // The first digits of a UUIDv7 are a timestamp, so the suffix comes from the end.
    let id = run.as_uuid().simple().to_string();
    let suffix = &id[id.len() - 8..];
    Some(format!("olympus/{key}-{suffix}-{}", role.as_str()))
}

/// `<run id>-<role>`, `None` for a role without a worktree.
pub fn worktree_dir_name(run: RunId, role: Role) -> Option<String> {
    owns_a_branch(role).then(|| format!("{run}-{}", role.as_str()))
}
