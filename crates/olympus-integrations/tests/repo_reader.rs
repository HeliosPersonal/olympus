//! Acceptance tests for the git repository reader at a pinned revision (AC-01, T1).
//!
//! These tests run the real `git` binary against temporary repositories and need no database.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use olympus_app::workflow::repo::RepoReader;
use olympus_domain::workflow::context_pack::PathFact;
use olympus_integrations::git::GitRepoReader;
use olympus_testkit::{
    git::{GitDir, require_git, temp_git_repo},
    new_id,
};

/// Removes a scratch directory when the test ends, also when it fails.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("olympus-repo-reader-{}", new_id().simple())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/analyst-brief/repo-files")
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("path under the root")
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every regular file of the fixture, relative to its root, sorted.
fn fixture_files() -> Vec<String> {
    fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("read the fixture directory") {
            let path = entry.expect("fixture entry").path();
            if path.is_dir() {
                collect(root, &path, out);
            } else {
                out.push(relative(root, &path));
            }
        }
    }
    let root = fixture_root();
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();
    files
}

/// Copies the fixture files into `to`, creating the directories they need.
fn copy_fixture(to: &Path) {
    for rel in fixture_files() {
        let target = to.join(&rel);
        std::fs::create_dir_all(target.parent().expect("file has a parent"))
            .expect("create a fixture directory");
        std::fs::copy(fixture_root().join(&rel), &target).expect("copy a fixture file");
    }
}

/// The work tree of a repository made by `temp_git_repo`: the parent of its `.git` directory.
fn work_tree(git: &GitDir) -> PathBuf {
    git.path
        .parent()
        .expect("the .git directory has a parent")
        .to_path_buf()
}

/// Recursive listing of a directory: relative paths and file bytes, directories with no bytes.
fn listing(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn list(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("read a directory") {
            let path = entry.expect("directory entry").path();
            if path.is_dir() {
                out.insert(format!("{}/", relative(root, &path)), Vec::new());
                list(root, &path, out);
            } else {
                out.insert(
                    relative(root, &path),
                    std::fs::read(&path).expect("read a file"),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    list(root, root, &mut out);
    out
}

fn expect_ok<T, E>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(_) => panic!("{what} must succeed"),
    }
}

#[tokio::test]
async fn explorer_read_is_read_only() {
    require_git();
    let (git, sha) = temp_git_repo(&fixture_root());
    let root = work_tree(&git);
    let reader = GitRepoReader::new(git.path.clone());
    let before = listing(&root);

    assert!(expect_ok(reader.has_commit(&sha).await, "has_commit"));
    for file in fixture_files() {
        let fact = expect_ok(reader.path_fact(&sha, &file).await, "path_fact");
        assert!(
            matches!(fact, PathFact::File { .. }),
            "{file} is a regular file at the pinned revision"
        );
    }

    let commands = reader.invoked();
    assert!(!commands.is_empty(), "the reader ran git");
    assert!(
        commands.iter().all(|command| command == "cat-file"),
        "the reader only reads: {commands:?}"
    );
    assert_eq!(
        listing(&root),
        before,
        "the explorer wrote nothing into the repository"
    );
}

#[tokio::test]
async fn line_counts_at_revision() {
    require_git();
    let (git, sha) = temp_git_repo(&fixture_root());
    let reader = GitRepoReader::new(git.path.clone());

    assert!(expect_ok(reader.has_commit(&sha).await, "has_commit"));
    for (path, lines) in [
        ("src/lib.rs", 40),
        ("src/empty.rs", 0),
        ("AGENTS.md", 12),
        ("docs/no-newline.txt", 2),
    ] {
        match expect_ok(reader.path_fact(&sha, path).await, "path_fact") {
            PathFact::File { lines: counted } => {
                assert_eq!(counted, lines, "line count of {path}");
            }
            _ => panic!("{path} must be a file at the pinned revision"),
        }
    }
}

#[tokio::test]
async fn reads_pinned_commit_not_worktree() {
    require_git();
    let (git, sha) = temp_git_repo(&fixture_root());
    let root = work_tree(&git);
    std::fs::write(root.join("src/lib.rs"), "// changed after the commit\n")
        .expect("change the working file");
    std::fs::write(root.join("untracked.rs"), "fn untracked() {}\n")
        .expect("add an untracked file");
    let reader = GitRepoReader::new(git.path.clone());

    match expect_ok(reader.path_fact(&sha, "src/lib.rs").await, "path_fact") {
        PathFact::File { lines } => assert_eq!(lines, 40, "the commit has 40 lines"),
        _ => panic!("src/lib.rs must be a file at the pinned revision"),
    }
    assert!(
        matches!(
            expect_ok(reader.path_fact(&sha, "untracked.rs").await, "path_fact"),
            PathFact::Absent
        ),
        "an untracked file is not at the pinned revision"
    );
}

#[tokio::test]
async fn missing_directory_and_symlink() {
    require_git();
    let scratch = Scratch::new();
    copy_fixture(&scratch.0);
    std::os::unix::fs::symlink("decisions.md", scratch.0.join("docs/link.md"))
        .expect("create the symlink before the commit");
    let (git, sha) = temp_git_repo(&scratch.0);
    let reader = GitRepoReader::new(git.path.clone());

    assert!(
        matches!(
            expect_ok(reader.path_fact(&sha, "no/such/file.rs").await, "path_fact"),
            PathFact::Absent
        ),
        "a missing path is absent"
    );
    assert!(
        matches!(
            expect_ok(reader.path_fact(&sha, "src").await, "path_fact"),
            PathFact::NotAFile
        ),
        "a directory is not a file"
    );
    assert!(
        matches!(
            expect_ok(reader.path_fact(&sha, "docs/link.md").await, "path_fact"),
            PathFact::NotAFile
        ),
        "a symlink is not a file"
    );
}

#[tokio::test]
async fn unknown_commit_is_false() {
    require_git();
    let (git, _sha) = temp_git_repo(&fixture_root());
    let reader = GitRepoReader::new(git.path.clone());

    assert!(
        !expect_ok(
            reader
                .has_commit("0123456789abcdef0123456789abcdef01234567")
                .await,
            "has_commit"
        ),
        "a commit that the repository does not contain is not there"
    );
}
