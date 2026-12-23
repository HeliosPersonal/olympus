//! Acceptance tests for the workspace transport inside an agent Job (AC-03, T3).
//!
//! Real `git` on temporary repositories, no database.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use olympus_app::agent::ports::{JobWorkspace, ResultRequest, WorkspaceError};
use olympus_domain::redact::SecretRegistry;
use olympus_integrations::agent::GitJobWorkspace;
use olympus_testkit::git::{block_readers, temp_git_repo};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@olympus.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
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

/// A search path whose `git` never ends: the shell itself waits on a FIFO, without children.
fn endless_git(dir: &Path) -> String {
    std::fs::create_dir(dir).expect("create the search path");
    let program = dir.join("git");
    // A child writes the script, so no thread of this process can leave it open for writing
    // while it is executed.
    let written = Command::new("sh")
        .args([
            "-c",
            r#"printf '#!/bin/sh\nread -r line < "$0.fifo"\n' > "$1" && chmod +x "$1""#,
            "sh",
        ])
        .arg(&program)
        .status()
        .expect("run sh");
    assert!(written.success(), "the script is written");
    block_readers(&dir.join("git.fifo"));
    dir.to_str().expect("utf-8").to_owned()
}

#[tokio::test]
async fn workspace_roundtrip() {
    let seed = TempDir::new().expect("seed");
    std::fs::write(seed.path().join("app.txt"), "one\n").expect("seed file");
    let (repo, first) = temp_git_repo(seed.path());
    let source = repo.path.parent().expect("work tree");
    git(source, &["checkout", "--quiet", "-b", "role"]);
    std::fs::write(source.join("app.txt"), "two\n").expect("change");
    git(source, &["commit", "--quiet", "-am", "checkpoint"]);
    let tip = git(source, &["rev-parse", "HEAD"]);

    let scratch = TempDir::new().expect("scratch");
    let bundle = scratch.path().join("workspace.bundle");
    let bundle_arg = bundle.to_str().expect("utf-8");
    git(source, &["bundle", "create", bundle_arg, "HEAD", "role"]);
    let workspace = GitJobWorkspace::default();

    // `source_revision` and `resume_sha` are both reached through the same call.
    for (name, sha, content) in [("source", &first, "one\n"), ("resume", &tip, "two\n")] {
        let dir = scratch.path().join(name);
        workspace
            .clone_bundle(&bundle, &dir, sha)
            .await
            .expect("clone the bundle");
        assert_eq!(&git(&dir, &["rev-parse", "HEAD"]), sha, "{name}");
        assert_eq!(
            git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "HEAD",
            "detached"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("app.txt")).expect("file"),
            content
        );
    }

    let wrong = "0123456789abcdef0123456789abcdef01234567";
    let result = workspace
        .clone_bundle(&bundle, &scratch.path().join("wrong"), wrong)
        .await;
    match result {
        Err(WorkspaceError::HeadMismatch { expected, .. }) => assert_eq!(expected, wrong),
        other => panic!("a wrong sha is a head mismatch, got {other:?}"),
    }

    // The result is built from the input bundle and the files of the tree the agent worked in.
    let dir = scratch.path().join("resume");
    let registry = SecretRegistry::new();
    let request = |out| ResultRequest {
        input_bundle: &bundle,
        tree: &dir,
        start: &tip,
        message: "olympus: implement iteration 0",
        registry: &registry,
        out,
    };
    let empty = scratch.path().join("empty.bundle");
    let unchanged = workspace
        .bundle_result(request(&empty))
        .await
        .expect("no change");
    assert_eq!(unchanged, None);
    assert!(!empty.exists(), "nothing is bundled without a change");

    std::fs::write(dir.join("app.txt"), "three\n").expect("edit");
    std::fs::write(dir.join("new.txt"), "new\n").expect("add");
    let result_bundle = scratch.path().join("result.bundle");
    let sha = workspace
        .bundle_result(request(&result_bundle))
        .await
        .expect("result")
        .expect("something changed");
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD"]),
        tip,
        "the agent repository is not committed to"
    );

    let result_arg = result_bundle.to_str().expect("utf-8");
    git(source, &["bundle", "verify", "--quiet", result_arg]);
    git(source, &["fetch", "--quiet", result_arg, "HEAD"]);
    assert_eq!(git(source, &["rev-parse", "FETCH_HEAD"]), sha);
    assert_eq!(
        git(source, &["rev-list", &format!("{tip}..FETCH_HEAD")]),
        sha
    );
    assert_eq!(git(source, &["rev-parse", "FETCH_HEAD^"]), tip);
    assert_eq!(
        git(source, &["log", "-1", "--format=%s", "FETCH_HEAD"]),
        "olympus: implement iteration 0"
    );
    assert_eq!(git(source, &["show", "FETCH_HEAD:app.txt"]), "three");
    assert_eq!(git(source, &["show", "FETCH_HEAD:new.txt"]), "new");

    let hurried = GitJobWorkspace::with_limits(Duration::from_millis(200), u64::MAX)
        .with_search_path(Some(endless_git(&scratch.path().join("endless"))));
    let out = scratch.path().join("late.bundle");
    let late = tokio::time::timeout(
        Duration::from_secs(30),
        hurried.bundle_result(request(&out)),
    )
    .await
    .expect("the command ends by its time limit");
    assert!(
        matches!(&late, Err(WorkspaceError::Git(message)) if message.contains("time limit")),
        "a git command over the time limit fails, got {late:?}"
    );

    let small = GitJobWorkspace::with_limits(Duration::from_secs(600), 16);
    let out = scratch.path().join("capped.bundle");
    let capped = small.bundle_result(request(&out)).await;
    assert!(
        matches!(capped, Err(WorkspaceError::TooLarge(_))),
        "a bundle over the cap is refused, got {capped:?}"
    );
}

/// A clone of an input bundle, for an agent to change.
struct Workspace {
    scratch: TempDir,
    bundle: PathBuf,
    start: String,
    tree: PathBuf,
}

impl Workspace {
    async fn new() -> Self {
        let seed = TempDir::new().expect("seed");
        std::fs::write(seed.path().join("app.txt"), "one\n").expect("seed file");
        std::fs::write(seed.path().join("old.txt"), "x".repeat(100)).expect("seed file");
        let (repo, start) = temp_git_repo(seed.path());
        let source = repo.path.parent().expect("work tree");
        let scratch = TempDir::new().expect("scratch");
        let bundle = scratch.path().join("workspace.bundle");
        let bundle_arg = bundle.to_str().expect("utf-8");
        git(source, &["bundle", "create", bundle_arg, "HEAD"]);
        let tree = scratch.path().join("repo");
        GitJobWorkspace::default()
            .clone_bundle(&bundle, &tree, &start)
            .await
            .expect("clone the bundle");
        Self {
            scratch,
            bundle,
            start,
            tree,
        }
    }

    async fn result(&self, workspace: &GitJobWorkspace) -> Result<Option<String>, WorkspaceError> {
        workspace
            .bundle_result(ResultRequest {
                input_bundle: &self.bundle,
                tree: &self.tree,
                start: &self.start,
                message: "olympus: implement iteration 0",
                registry: &SecretRegistry::new(),
                out: &self.scratch.path().join("result.bundle"),
            })
            .await
    }
}

#[tokio::test]
async fn changed_blobs_are_capped() {
    // `old.txt` is over both limits and stays as it was, so it does not count.
    let limited = || GitJobWorkspace::default().with_blob_limits(10, 25);
    for (label, files, fits) in [
        ("10 bytes", vec![("new.txt", 10)], true),
        ("11 bytes", vec![("new.txt", 11)], false),
        ("a changed file of 11 bytes", vec![("app.txt", 11)], false),
        ("two of 9 bytes", vec![("a", 9), ("b", 9)], true),
        (
            "three of 9 bytes",
            vec![("a", 9), ("b", 9), ("c", 9)],
            false,
        ),
    ] {
        let workspace = Workspace::new().await;
        for (index, (name, size)) in files.into_iter().enumerate() {
            // Different content, so that no two files share a blob.
            let content = index.to_string().repeat(size);
            std::fs::write(workspace.tree.join(name), content).expect("a changed file");
        }
        let result = workspace.result(&limited()).await;
        if fits {
            assert!(matches!(result, Ok(Some(_))), "{label}: {result:?}");
        } else {
            assert!(
                matches!(result, Err(WorkspaceError::TooLarge(_))),
                "{label}: {result:?}"
            );
            assert!(!workspace.scratch.path().join("result.bundle").exists());
        }
    }
}

#[tokio::test]
async fn empty_nested_repository_is_rejected() {
    let workspace = Workspace::new().await;
    let nested = workspace.tree.join("nested");
    std::fs::create_dir(&nested).expect("nested");
    git(&nested, &["init", "--quiet"]);
    let result = workspace.result(&GitJobWorkspace::default()).await;
    assert!(
        matches!(result, Err(WorkspaceError::Rejected(_))),
        "{result:?}"
    );
}
