//! Acceptance tests of the composition of two commits in the bare mirror (AC-07, T7). The real
//! `git` binary, a mirror made with `GitMirror::fetch` and no database. Nothing of the
//! repository runs: no hook, no attribute, no filter.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use olympus_app::{
    verification::ports::{CompositionRepository, Merge},
    worktrees::{mirror::RepositoryMirror, ports::WorktreeGitError},
};
use olympus_domain::{evidence::TreeEntry, ids::RunId};
use olympus_integrations::{
    mirror::GitMirror, settings::WorktreeSettings, worktrees::GitWorktrees,
};
use olympus_testkit::{
    executable::write_executable,
    git::{GitDir, temp_git_repo},
    new_id,
};
use tempfile::TempDir;

const SLUG: &str = "fixture";
const MESSAGE: &str = "Olympus composition\n\nrun: r\nbrief: 1\n";

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "core.hooksPath=/dev/null"])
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

struct Repo {
    source: GitDir,
    base: String,
    settings: WorktreeSettings,
    scratch: TempDir,
}

impl Repo {
    fn new(files: &[(&str, &str)]) -> Self {
        let scratch = TempDir::new().expect("scratch directory");
        let dir = scratch.path().join("files");
        for (path, content) in files {
            write(&dir, path, content);
        }
        let (source, base) = temp_git_repo(&dir);
        let settings = WorktreeSettings {
            repo_cache: scratch.path().join("cache"),
            worktree_root: scratch.path().join("worktrees"),
            bundle_max_bytes: 1024 * 1024,
        };
        std::fs::create_dir_all(&settings.repo_cache).expect("create the cache");
        Self {
            source,
            base,
            settings,
            scratch,
        }
    }

    fn work_tree(&self) -> PathBuf {
        self.source
            .path
            .parent()
            .expect("a work tree")
            .to_path_buf()
    }

    /// A commit on a new branch from the base.
    fn commit(&self, branch: &str, files: &[(&str, &str)]) -> String {
        let dir = self.work_tree();
        git(&dir, &["checkout", "--quiet", "-b", branch, &self.base]);
        for (path, content) in files {
            write(&dir, path, content);
        }
        git(&dir, &["add", "--all", "--force"]);
        git(&dir, &["commit", "--quiet", "--message", branch]);
        git(&dir, &["rev-parse", "HEAD"])
    }

    /// A commit on a new branch from `parent`, which writes a file or, without content,
    /// removes it.
    fn commit_from(&self, branch: &str, parent: &str, changes: &[(&str, Option<&str>)]) -> String {
        let dir = self.work_tree();
        git(&dir, &["checkout", "--quiet", "-b", branch, parent]);
        for (path, content) in changes {
            match content {
                Some(content) => write(&dir, path, content),
                None => std::fs::remove_file(dir.join(path)).expect("remove a file"),
            }
        }
        git(&dir, &["add", "--all", "--force"]);
        git(&dir, &["commit", "--quiet", "--message", branch]);
        git(&dir, &["rev-parse", "HEAD"])
    }

    async fn mirror(&self) -> PathBuf {
        GitMirror::new(&self.settings)
            .fetch(SLUG, &self.work_tree().to_string_lossy())
            .await
            .expect("fetch the mirror");
        self.settings.repo_cache.join(format!("{SLUG}.git"))
    }

    fn composition(&self) -> GitWorktrees {
        GitWorktrees::new(&self.settings)
    }
}

fn write(dir: &Path, path: &str, content: &str) {
    let target = dir.join(path);
    std::fs::create_dir_all(target.parent().expect("a parent")).expect("create a directory");
    std::fs::write(target, content).expect("write a file");
}

fn verify_refs(mirror: &Path) -> String {
    git(
        mirror,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/olympus/",
        ],
    )
}

#[tokio::test]
async fn commit_is_deterministic() {
    let repo = Repo::new(&[
        ("src/lib.rs", "pub fn answer() -> u32 {\n    42\n}\n"),
        ("tests/acceptance/existing.rs", "// existing\n"),
    ]);
    let developer = repo.commit("developer", &[("src/feature.rs", "// feature\n")]);
    let qa = repo.commit("qa", &[("tests/acceptance/feature.rs", "// check\n")]);
    let mirror = repo.mirror().await;
    let composition = repo.composition();

    let merged = composition
        .merge_tree(SLUG, &repo.base, &developer, &qa)
        .await
        .expect("merge");
    let Merge::Clean { tree_sha } = merged else {
        panic!("a clean merge: {merged:?}");
    };
    assert_eq!(
        git(&mirror, &["ls-tree", "-r", "--name-only", &tree_sha]),
        "src/feature.rs\nsrc/lib.rs\ntests/acceptance/existing.rs\ntests/acceptance/feature.rs"
    );

    let parents = vec![developer.clone(), qa.clone()];
    let first = composition
        .commit_tree(SLUG, &tree_sha, &parents, MESSAGE)
        .await
        .expect("commit");
    let second = composition
        .commit_tree(SLUG, &tree_sha, &parents, MESSAGE)
        .await
        .expect("commit again");
    assert_eq!(first, second, "equal arguments give an equal commit");
    assert_eq!(
        git(&mirror, &["log", "-1", "--format=%T %P %at %ct", &first]),
        format!("{tree_sha} {developer} {qa} 0 0")
    );
    assert_eq!(
        git(&mirror, &["log", "-1", "--format=%B", &first]),
        MESSAGE.trim_end()
    );

    let reference = format!("refs/olympus/verify/{}/{first}", RunId(new_id()));
    assert_eq!(
        composition
            .resolve(SLUG, &reference)
            .await
            .expect("resolve"),
        None
    );
    composition
        .pin(SLUG, &reference, &first)
        .await
        .expect("pin");
    assert_eq!(
        composition
            .resolve(SLUG, &reference)
            .await
            .expect("resolve"),
        Some((first.clone(), tree_sha.clone()))
    );

    assert_eq!(
        composition
            .entries(SLUG, &first, &[])
            .await
            .expect("no prefixes"),
        Vec::new()
    );
    let prefixes = vec!["tests/acceptance/".to_owned()];
    let entry = |path: &str| TreeEntry {
        path: path.to_owned(),
        mode: "100644".to_owned(),
        object_id: git(&mirror, &["rev-parse", &format!("{first}:{path}")]),
    };
    let expected = vec![
        entry("tests/acceptance/existing.rs"),
        entry("tests/acceptance/feature.rs"),
    ];
    // A tree is accepted where the method takes a commit.
    for object in [&first, &tree_sha] {
        assert_eq!(
            composition
                .entries(SLUG, object, &prefixes)
                .await
                .expect("entries"),
            expected
        );
    }
}

#[tokio::test]
async fn conflicting_heads_are_reported() {
    let repo = Repo::new(&[("src/lib.rs", "pub fn answer() -> u32 {\n    42\n}\n")]);
    let developer = repo.commit("developer", &[("src/lib.rs", "// developer\n")]);
    let qa = repo.commit("qa", &[("src/lib.rs", "// qa\n")]);
    repo.mirror().await;
    assert_eq!(
        repo.composition()
            .merge_tree(SLUG, &repo.base, &developer, &qa)
            .await
            .expect("merge"),
        Merge::Conflicts(vec!["src/lib.rs".to_owned()])
    );
}

#[tokio::test]
async fn repository_attributes_and_hooks_are_ignored() {
    let repo = Repo::new(&[
        ("src/lib.rs", "pub fn answer() -> u32 {\n    42\n}\n"),
        (".gitattributes", "* merge=union\n"),
    ]);
    let developer = repo.commit("developer", &[("src/lib.rs", "// developer\n")]);
    let qa = repo.commit("qa", &[("src/lib.rs", "// qa\n")]);
    let mirror = repo.mirror().await;
    let marker = repo.scratch.path().join("hook-ran");
    for hook in ["post-update", "reference-transaction"] {
        write_executable(
            &mirror.join("hooks").join(hook),
            &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        );
    }
    let composition = repo.composition();

    assert_eq!(
        composition
            .merge_tree(SLUG, &repo.base, &developer, &qa)
            .await
            .expect("merge"),
        Merge::Conflicts(vec!["src/lib.rs".to_owned()])
    );
    // A ref update is what would run the hooks.
    let reference = format!("refs/olympus/verify/{}/{developer}", RunId(new_id()));
    composition
        .pin(SLUG, &reference, &developer)
        .await
        .expect("pin");
    assert!(!marker.exists(), "a hook of the repository ran");
}

#[tokio::test]
async fn pin_outside_verify_is_refused() {
    let repo = Repo::new(&[("src/lib.rs", "// base\n")]);
    let mirror = repo.mirror().await;
    let composition = repo.composition();
    for reference in [
        "refs/heads/olympus/fixture-1-00000000-developer",
        "refs/olympus/other",
        "refs/remotes/origin/main",
        "HEAD",
    ] {
        let before = git(&mirror, &["for-each-ref"]);
        let refused = composition.pin(SLUG, reference, &repo.base).await;
        assert!(
            matches!(refused, Err(WorktreeGitError::Git(_))),
            "{reference}: {refused:?}"
        );
        assert_eq!(git(&mirror, &["for-each-ref"]), before, "{reference}");
    }
    assert_eq!(verify_refs(&mirror), "");
}

const LIB: &str = "pub fn answer() -> u32 {\n    42\n}\n";
const EXISTING: &str = "// existing\n";

fn role_repo() -> Repo {
    Repo::new(&[
        ("src/lib.rs", LIB),
        ("tests/acceptance/existing.rs", EXISTING),
    ])
}

/// The files of the composition of `developer` and `qa` against the pinned base, with their
/// content.
async fn composed_files(
    repo: &Repo,
    mirror: &Path,
    developer: &str,
    qa: &str,
) -> Vec<(String, String)> {
    let merged = repo
        .composition()
        .merge_tree(SLUG, &repo.base, developer, qa)
        .await
        .expect("merge");
    let Merge::Clean { tree_sha } = merged else {
        panic!("a clean merge: {merged:?}");
    };
    git(mirror, &["ls-tree", "-r", "--name-only", &tree_sha])
        .lines()
        .map(|path| {
            let content = git(mirror, &["show", &format!("{tree_sha}:{path}")]);
            (path.to_owned(), content)
        })
        .collect()
}

fn files(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(path, content)| ((*path).to_owned(), content.trim_end().to_owned()))
        .collect()
}

#[tokio::test]
async fn qa_history_with_the_developer_commit_keeps_both_contributions() {
    let repo = role_repo();
    let developer = repo.commit(
        "developer",
        &[
            ("src/lib.rs", "// developer\n"),
            ("src/feature.rs", "// feature\n"),
        ],
    );
    // QA builds on the developer's commit and restores everything that is not a check.
    let qa = repo.commit_from(
        "qa",
        &developer,
        &[
            ("src/lib.rs", Some(LIB)),
            ("src/feature.rs", None),
            ("tests/acceptance/feature.rs", Some("// check\n")),
        ],
    );
    let mirror = repo.mirror().await;
    assert_eq!(
        git(&mirror, &["diff", "--name-only", &repo.base, &qa]),
        "tests/acceptance/feature.rs"
    );

    assert_eq!(
        composed_files(&repo, &mirror, &developer, &qa).await,
        files(&[
            ("src/feature.rs", "// feature\n"),
            ("src/lib.rs", "// developer\n"),
            ("tests/acceptance/existing.rs", EXISTING),
            ("tests/acceptance/feature.rs", "// check\n"),
        ])
    );
}

#[tokio::test]
async fn developer_history_with_the_qa_commit_keeps_both_contributions() {
    let repo = role_repo();
    let qa = repo.commit(
        "qa",
        &[
            ("tests/acceptance/existing.rs", "// stricter\n"),
            ("tests/acceptance/feature.rs", "// check\n"),
        ],
    );
    let developer = repo.commit_from(
        "developer",
        &qa,
        &[
            ("tests/acceptance/existing.rs", Some(EXISTING)),
            ("tests/acceptance/feature.rs", None),
            ("src/feature.rs", Some("// feature\n")),
        ],
    );
    let mirror = repo.mirror().await;
    assert_eq!(
        git(&mirror, &["diff", "--name-only", &repo.base, &developer]),
        "src/feature.rs"
    );

    assert_eq!(
        composed_files(&repo, &mirror, &developer, &qa).await,
        files(&[
            ("src/feature.rs", "// feature\n"),
            ("src/lib.rs", LIB),
            ("tests/acceptance/existing.rs", "// stricter\n"),
            ("tests/acceptance/feature.rs", "// check\n"),
        ])
    );
}

#[tokio::test]
async fn a_conflict_inside_shared_history_is_reported() {
    let repo = role_repo();
    let first = repo.commit("first", &[("src/lib.rs", "// first\n")]);
    let second = repo.commit_from("second", &first, &[("src/lib.rs", Some("// second\n"))]);
    repo.mirror().await;
    for (developer, qa) in [(&first, &second), (&second, &first)] {
        assert_eq!(
            repo.composition()
                .merge_tree(SLUG, &repo.base, developer, qa)
                .await
                .expect("merge"),
            Merge::Conflicts(vec!["src/lib.rs".to_owned()])
        );
    }
}

/// Two conflicting heads over a base whose `.gitattributes` would merge them silently.
async fn attributed() -> (Repo, PathBuf, String, String) {
    let repo = Repo::new(&[("src/lib.rs", LIB), (".gitattributes", "* merge=union\n")]);
    let developer = repo.commit("developer", &[("src/lib.rs", "// developer\n")]);
    let qa = repo.commit("qa", &[("src/lib.rs", "// qa\n")]);
    let mirror = repo.mirror().await;
    (repo, mirror, developer, qa)
}

async fn assert_conflict(repo: &Repo, developer: &str, qa: &str) {
    assert_eq!(
        repo.composition()
            .merge_tree(SLUG, &repo.base, developer, qa)
            .await
            .expect("merge"),
        Merge::Conflicts(vec!["src/lib.rs".to_owned()])
    );
}

#[tokio::test]
async fn attributes_of_the_mirror_head_never_apply() {
    let (repo, mirror, developer, qa) = attributed().await;
    git(&mirror, &["update-ref", "--no-deref", "HEAD", &repo.base]);
    assert_eq!(git(&mirror, &["rev-parse", "HEAD"]), repo.base);
    assert_conflict(&repo, &developer, &qa).await;
}

#[tokio::test]
async fn attributes_of_a_configured_tree_never_apply() {
    let (repo, mirror, developer, qa) = attributed().await;
    git(&mirror, &["config", "attr.tree", &repo.base]);
    // The setup works: plain `git` applies the attribute and reports no conflict.
    let merge_base = format!("--merge-base={}", repo.base);
    git(
        &mirror,
        &["merge-tree", "--write-tree", &merge_base, &developer, &qa],
    );
    assert_conflict(&repo, &developer, &qa).await;
}

/// A mirror with one commit and a lock of a verify ref that is `age` old.
async fn locked_ref(repo: &Repo, age: Duration) -> (String, PathBuf) {
    let mirror = repo.mirror().await;
    let reference = format!("refs/olympus/verify/{}/{}", RunId(new_id()), repo.base);
    let lock = mirror.join(format!("{reference}.lock"));
    std::fs::create_dir_all(lock.parent().expect("a parent")).expect("create the ref directory");
    let file = std::fs::File::create(&lock).expect("create the lock");
    let created = file
        .metadata()
        .and_then(|meta| meta.modified())
        .expect("the time of the lock");
    file.set_modified(created - age)
        .expect("set the time of the lock");
    (reference, lock)
}

#[tokio::test]
async fn stale_verification_lock_is_removed() {
    let repo = role_repo();
    let (reference, lock) = locked_ref(&repo, Duration::from_secs(601)).await;
    let composition = repo.composition();

    composition
        .pin(SLUG, &reference, &repo.base)
        .await
        .expect("pin over a stale lock");

    assert!(!lock.exists(), "the stale lock remains");
    let pinned = composition
        .resolve(SLUG, &reference)
        .await
        .expect("resolve");
    assert_eq!(pinned.map(|found| found.0), Some(repo.base.clone()));
}

#[tokio::test]
async fn fresh_verification_lock_is_kept() {
    let repo = role_repo();
    let (reference, lock) = locked_ref(&repo, Duration::ZERO).await;

    let refused = repo.composition().pin(SLUG, &reference, &repo.base).await;

    assert!(refused.is_err(), "pinned over a live lock");
    assert!(lock.exists(), "the live lock was removed");
}
