//! The one place that builds a `git` command for the mirrors and the worktrees.

use std::{
    ffi::OsStr,
    process::{Output, Stdio},
};

use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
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
        .process_group(0)
        .kill_on_drop(true);
    command
}

/// Owns the process group until the whole Git operation has completed.
pub(crate) struct GitGroup(Option<Pid>);

impl GitGroup {
    pub(crate) fn new(child: &tokio::process::Child) -> Self {
        Self(
            child
                .id()
                .and_then(|id| i32::try_from(id).ok())
                .map(Pid::from_raw),
        )
    }
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for GitGroup {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            let _ = killpg(group, Signal::SIGKILL);
        }
    }
}

/// Like `Command::output`, but also terminates Git's helpers if the future is dropped.
pub(crate) async fn output(mut command: Command) -> std::io::Result<Output> {
    let child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut group = GitGroup::new(&child);
    let output = child.wait_with_output().await?;
    group.disarm();
    Ok(output)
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
