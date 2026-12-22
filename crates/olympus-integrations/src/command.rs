//! The one place that builds a `git` command for the mirrors and the worktrees.

use std::{
    ffi::OsStr,
    process::{Output, Stdio},
};

use tokio::process::Command;

/// Variables of the host that would redirect or reconfigure `git`.
const REMOVED: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

/// A `git` command without the system and global configuration and without hooks.
pub(crate) fn git() -> Command {
    let mut command = Command::new("git");
    for name in REMOVED {
        command.env_remove(name);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_ALLOW_PROTOCOL", "file:https")
        .env("GIT_AUTHOR_NAME", "Olympus")
        .env("GIT_AUTHOR_EMAIL", "olympus@localhost")
        .env("GIT_COMMITTER_NAME", "Olympus")
        .env("GIT_COMMITTER_EMAIL", "olympus@localhost")
        .args(["--no-pager", "-c", "core.hooksPath=/dev/null"])
        .args(["-c", "core.attributesFile=/dev/null"])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    command
}

/// [`git`] on a repository that is named explicitly, so that nothing is discovered.
pub(crate) fn git_in(git_dir: impl AsRef<OsStr>) -> Command {
    let mut command = git();
    command.arg("--git-dir").arg(git_dir);
    command
}

/// The message of a failed command.
pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
}

/// The standard output without surrounding white space.
pub(crate) fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
