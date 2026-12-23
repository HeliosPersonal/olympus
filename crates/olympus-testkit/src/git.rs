//! Throwaway git repositories for tests.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// Panics when `git` cannot run, so that a test never skips silently.
pub fn require_git() {
    let available = Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(available, "git is required for agent-delivery tests");
}

/// Replaces `path` with a FIFO that nothing writes to, so that a process that opens it for
/// reading stays there until it is killed. A `git` time limit is then reached for certain,
/// however fast the machine is.
pub fn block_readers(path: &Path) {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            panic!("remove {}: {error}", path.display())
        }
        _ => {}
    }
    let made = Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("run mkfifo");
    assert!(made.success(), "mkfifo {} failed", path.display());
}

/// The `.git` directory of a temporary repository. Dropping it removes the whole repository.
pub struct GitDir {
    pub path: PathBuf,
}

impl Drop for GitDir {
    fn drop(&mut self) {
        if let Some(root) = self.path.parent() {
            // Best effort: a leftover temporary directory must not fail a test.
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// Copies `files_dir`, keeping symlinks, into a new repository with one commit and returns the
/// repository and the commit id.
pub fn temp_git_repo(files_dir: &Path) -> (GitDir, String) {
    require_git();
    let root = std::env::temp_dir().join(format!("olympus-git-{}", crate::new_id().simple()));
    let repo = GitDir {
        path: root.join(".git"),
    };
    copy_tree(files_dir, &root);
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "--all", "--force"]);
    git(&root, &["commit", "--quiet", "--message", "fixture"]);
    let sha = git(&root, &["rev-parse", "HEAD"]);
    (repo, sha)
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create a repository directory");
    for entry in std::fs::read_dir(from).expect("read the fixture directory") {
        let entry = entry.expect("fixture entry");
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().expect("fixture entry type");
        if kind.is_dir() {
            copy_tree(&source, &target);
        } else if kind.is_symlink() {
            let link = std::fs::read_link(&source).expect("read a fixture symlink");
            std::os::unix::fs::symlink(link, &target).expect("copy a fixture symlink");
        } else {
            std::fs::copy(&source, &target).expect("copy a fixture file");
        }
    }
}

/// Runs `git` in `root` without the host configuration and returns its trimmed output.
fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Olympus Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@olympus.invalid")
        .env("GIT_COMMITTER_NAME", "Olympus Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@olympus.invalid")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}
