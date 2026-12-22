//! Acceptance tests for the workspace transport inside an agent Job (AC-03, T3).
//!
//! Real `git` on temporary repositories, no database.

// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]

use std::{path::Path, process::Command};

use olympus_app::agent::ports::{JobWorkspace, WorkspaceError};
use olympus_integrations::agent::GitJobWorkspace;
use olympus_testkit::git::temp_git_repo;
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
    let workspace = GitJobWorkspace;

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

    let dir = scratch.path().join("resume");
    let unchanged = workspace.commit_all(&dir, "nothing").await.expect("commit");
    assert_eq!(unchanged, None);
    let empty = scratch.path().join("empty.bundle");
    assert!(
        !workspace
            .bundle_since(&dir, &tip, &empty)
            .await
            .expect("bundle")
    );

    std::fs::write(dir.join("app.txt"), "three\n").expect("edit");
    std::fs::write(dir.join("new.txt"), "new\n").expect("add");
    let sha = workspace
        .commit_all(&dir, "olympus: implement iteration 0")
        .await
        .expect("commit")
        .expect("something changed");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        git(&dir, &["log", "-1", "--format=%s"]),
        "olympus: implement iteration 0"
    );
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");

    let result_bundle = scratch.path().join("result.bundle");
    assert!(
        workspace
            .bundle_since(&dir, &tip, &result_bundle)
            .await
            .expect("bundle")
    );
    let result_arg = result_bundle.to_str().expect("utf-8");
    git(source, &["bundle", "verify", "--quiet", result_arg]);
    git(source, &["fetch", "--quiet", result_arg, "HEAD"]);
    assert_eq!(
        git(source, &["rev-list", &format!("{tip}..FETCH_HEAD")]),
        sha
    );
}
