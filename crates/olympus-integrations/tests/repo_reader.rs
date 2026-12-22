//! Acceptance tests for the git repository reader at a pinned revision (AC-01, T1).
//!
//! These tests run the real `git` binary against temporary repositories and need no database.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

use olympus_app::{
    agent::ports::InstructionSource,
    workflow::repo::{RepoError, RepoReader},
};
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

/// Runs `git` against `git_dir` and returns its trimmed standard output.
fn git(git_dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("--git-dir")
        .arg(git_dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[tokio::test]
async fn dot_and_empty_segments_are_absent() {
    require_git();
    let (git_dir, sha) = temp_git_repo(&fixture_root());
    let reader = GitRepoReader::new(git_dir.path.clone());

    for path in [
        "./AGENTS.md",
        "docs//decisions.md",
        "docs/./decisions.md",
        "a//b",
        "a/./b",
    ] {
        assert!(
            matches!(
                expect_ok(reader.path_fact(&sha, path).await, "path_fact"),
                PathFact::Absent
            ),
            "{path:?} is absent at the pinned revision, not an error"
        );
    }
}

#[tokio::test]
async fn bare_repository_reads_pinned_revision() {
    require_git();
    let (work, sha) = temp_git_repo(&fixture_root());
    let scratch = Scratch::new();
    let bare = scratch.0.join("bare.git");
    let output = Command::new("git")
        .arg("clone")
        .arg("--bare")
        .arg(work.path.parent().expect("work tree"))
        .arg(&bare)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("clone bare");
    assert!(output.status.success(), "the bare clone is made");
    let reader = GitRepoReader::new(bare);

    assert!(expect_ok(reader.has_commit(&sha).await, "has_commit"));
    match expect_ok(reader.path_fact(&sha, "src/lib.rs").await, "path_fact") {
        PathFact::File { lines } => assert_eq!(lines, 40, "bare repository line count"),
        _ => panic!("src/lib.rs is a file in the bare repository"),
    }
    for path in ["./AGENTS.md", "a//b", "a/./b"] {
        assert!(
            matches!(
                expect_ok(reader.path_fact(&sha, path).await, "path_fact"),
                PathFact::Absent
            ),
            "{path:?} is absent in the bare repository"
        );
    }
}

#[tokio::test]
async fn quoted_and_tab_names_read_at_revision() {
    require_git();
    let scratch = Scratch::new();
    copy_fixture(&scratch.0);
    std::fs::write(scratch.0.join("say \"hi\".rs"), "one\ntwo\nthree\n")
        .expect("write quoted name");
    std::fs::write(scratch.0.join("tab\tname.txt"), "first\nsecond").expect("write tab name");
    let (git_dir, sha) = temp_git_repo(&scratch.0);
    let reader = GitRepoReader::new(git_dir.path.clone());

    match expect_ok(reader.path_fact(&sha, "say \"hi\".rs").await, "path_fact") {
        PathFact::File { lines } => assert_eq!(lines, 3, "quoted name line count"),
        _ => panic!("a committed file with a double quote in its name is a file"),
    }
    match expect_ok(reader.path_fact(&sha, "tab\tname.txt").await, "path_fact") {
        PathFact::File { lines } => assert_eq!(lines, 2, "tab name line count"),
        _ => panic!("a committed file with a tab in its name is a file"),
    }
}

#[tokio::test]
async fn replaced_blob_keeps_committed_lines() {
    require_git();
    let (git_dir, sha) = temp_git_repo(&fixture_root());
    let committed = git(&git_dir.path, &["rev-parse", &format!("{sha}:src/lib.rs")]);
    let replacement = {
        let output = Command::new("git")
            .arg("--git-dir")
            .arg(&git_dir.path)
            .args(["hash-object", "-w", "--stdin"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn hash-object");
        let mut output = output;
        use std::io::Write;
        output
            .stdin
            .take()
            .expect("stdin")
            .write_all(b"only one line\n")
            .expect("write replacement");
        let out = output.wait_with_output().expect("hash-object");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    git(&git_dir.path, &["replace", &committed, &replacement]);
    let reader = GitRepoReader::new(git_dir.path.clone());

    match expect_ok(reader.path_fact(&sha, "src/lib.rs").await, "path_fact") {
        PathFact::File { lines } => assert_eq!(
            lines, 40,
            "a git replace ref must not change the pinned revision"
        ),
        _ => panic!("src/lib.rs is a file at the pinned revision"),
    }
}

#[tokio::test]
async fn blob_over_cap_is_not_a_file() {
    require_git();
    const CAP: usize = 8 * 1024 * 1024;
    let scratch = Scratch::new();
    copy_fixture(&scratch.0);
    let at_cap: Vec<u8> = (0..CAP)
        .map(|i| if i % 80 == 79 { b'\n' } else { b'a' })
        .collect();
    std::fs::write(scratch.0.join("at_cap.txt"), &at_cap).expect("write the cap-sized file");
    let mut over = at_cap.clone();
    over.extend_from_slice(b"a\n");
    std::fs::write(scratch.0.join("over_cap.txt"), &over).expect("write the over-cap file");
    let (git_dir, sha) = temp_git_repo(&scratch.0);
    let reader = GitRepoReader::new(git_dir.path.clone());

    match expect_ok(reader.path_fact(&sha, "at_cap.txt").await, "path_fact") {
        PathFact::File { .. } => {}
        _ => panic!("a blob of exactly 8 MiB is read"),
    }
    let fact = reader.path_fact(&sha, "over_cap.txt").await;
    assert!(
        matches!(fact, Ok(PathFact::NotAFile)),
        "a blob over 8 MiB is reported as not a readable file, so the pack is rejected and no error is raised"
    );
}

/// Commits everything in `root` with a fixture identity and returns the commit id.
fn commit_all(git_dir: &Path, root: &Path) -> String {
    let tree = root.to_str().expect("utf-8 work tree");
    git(git_dir, &["--work-tree", tree, "add", "--all"]);
    git(
        git_dir,
        &[
            "--work-tree",
            tree,
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@olympus.invalid",
            "commit",
            "--quiet",
            "--message",
            "change",
        ],
    );
    git(git_dir, &["rev-parse", "HEAD"])
}

#[tokio::test]
async fn agents_md_blob_at_pinned_revision() {
    require_git();
    let (git_dir, sha) = temp_git_repo(&fixture_root());
    let root = work_tree(&git_dir);
    let original = std::fs::read_to_string(root.join("AGENTS.md")).expect("AGENTS.md");
    let blob = git(&git_dir.path, &["rev-parse", &format!("{sha}:AGENTS.md")]);

    std::fs::write(root.join("AGENTS.md"), "# Changed later\n").expect("change");
    let changed = commit_all(&git_dir.path, &root);
    assert_ne!(changed, sha);
    let reader = GitRepoReader::new(git_dir.path.clone());

    let agents = expect_ok(reader.agents_md(&sha).await, "agents_md").expect("present");
    assert_eq!(agents.content, original);
    assert_eq!(agents.blob_sha, blob);

    std::fs::remove_file(root.join("AGENTS.md")).expect("remove");
    let without = commit_all(&git_dir.path, &root);
    assert!(expect_ok(reader.agents_md(&without).await, "agents_md").is_none());

    let rejected = |name: &'static str, revision: String| {
        let reader = GitRepoReader::new(git_dir.path.clone());
        async move {
            assert!(
                matches!(reader.agents_md(&revision).await, Err(RepoError::Git(_))),
                "{name} is an error"
            );
        }
    };
    std::os::unix::fs::symlink("docs/decisions.md", root.join("AGENTS.md")).expect("symlink");
    rejected("a symlink", commit_all(&git_dir.path, &root)).await;

    std::fs::remove_file(root.join("AGENTS.md")).expect("remove");
    std::fs::create_dir(root.join("AGENTS.md")).expect("directory");
    std::fs::write(root.join("AGENTS.md/inner"), "x\n").expect("inner");
    rejected("a directory", commit_all(&git_dir.path, &root)).await;

    std::fs::remove_file(root.join("AGENTS.md/inner")).expect("remove");
    std::fs::remove_dir(root.join("AGENTS.md")).expect("remove");
    std::fs::write(root.join("AGENTS.md"), "x".repeat(200_001)).expect("large");
    rejected("over 200000 bytes", commit_all(&git_dir.path, &root)).await;

    std::fs::write(root.join("AGENTS.md"), [0xff, 0xfe, b'\n']).expect("binary");
    rejected("non-UTF-8", commit_all(&git_dir.path, &root)).await;
}
