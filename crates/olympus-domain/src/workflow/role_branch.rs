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
    owns_a_branch(role)
        .then(|| name(task_key, run, role.as_str()))
        .flatten()
}

/// The branch of the composed head of a run, `olympus/<task key>-<run suffix>-integration`.
pub fn integration_branch_name(task_key: &str, run: RunId) -> Option<String> {
    name(task_key, run, "integration")
}

fn name(task_key: &str, run: RunId, ending: &str) -> Option<String> {
    let key: String = task_key
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            lower @ ('a'..='z' | '0'..='9') => lower,
            _ => '-',
        })
        .take(MAX_KEY_CHARS)
        .collect();
    if key.bytes().all(|byte| byte == b'-') {
        return None;
    }
    // The first digits of a UUIDv7 are a timestamp, so the suffix comes from the end.
    let id = run.as_uuid().simple().to_string();
    let suffix = &id[id.len() - 8..];
    Some(format!("olympus/{key}-{suffix}-{ending}"))
}

/// `<run id>-<role>`, `None` for a role without a worktree.
pub fn worktree_dir_name(run: RunId, role: Role) -> Option<String> {
    owns_a_branch(role).then(|| format!("{run}-{}", role.as_str()))
}

/// The run of a directory that [`worktree_dir_name`] names, `None` for any other name.
pub fn run_of_worktree_dir(name: &str) -> Option<RunId> {
    [Role::Developer, Role::Qa].into_iter().find_map(|role| {
        let id = name.strip_suffix(role.as_str())?.strip_suffix('-')?;
        let run: RunId = id.parse().ok()?;
        // An id has several spellings, and only one of them is a name of ours.
        (run.to_string() == id).then_some(run)
    })
}
