//! Acceptance tests of the run sources of the agent delivery (AC-08, T8): the real `git`
//! binary, a mirror made with `GitMirror::fetch`, no database and no network.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use chrono::{DateTime, Utc};
use olympus_app::{
    agent::ports::JobWorkspace,
    delivery::ports::RunSources,
    worktrees::{mirror::RepositoryMirror, ports::WorktreeGitError},
};
use olympus_domain::{
    agent_contract::{ModelSource, Usage},
    workflow::context_pack::PathFact,
};
use olympus_integrations::{
    agent::GitJobWorkspace, delivery_sources::GitRunSources, mirror::GitMirror,
    settings::WorktreeSettings,
};
use olympus_testkit::git::{GitDir, temp_git_repo};
use tempfile::TempDir;

const SLUG: &str = "fixture";
const MALFORMED: &str =
    include_str!("../../../tests/fixtures/agent-clients/claude/malformed_line.jsonl");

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
    _source: GitDir,
    base: String,
    mirrors: PathBuf,
    scratch: TempDir,
}

impl Repo {
    async fn new() -> Self {
        let files = TempDir::new().expect("files");
        for (path, content) in [("src/lib.rs", "one\ntwo\n"), ("AGENTS.md", "rules\n")] {
            let target = files.path().join(path);
            std::fs::create_dir_all(target.parent().expect("a parent")).expect("a directory");
            std::fs::write(target, content).expect("write a file");
        }
        let (source, base) = temp_git_repo(files.path());
        let scratch = TempDir::new().expect("scratch");
        let settings = WorktreeSettings {
            repo_cache: scratch.path().join("cache"),
            worktree_root: scratch.path().join("worktrees"),
            bundle_max_bytes: 209_715_200,
        };
        std::fs::create_dir_all(&settings.repo_cache).expect("create the cache");
        GitMirror::new(&settings)
            .fetch(SLUG, &source.path.to_string_lossy())
            .await
            .expect("fetch the mirror");
        Self {
            _source: source,
            base,
            mirrors: settings.repo_cache,
            scratch,
        }
    }

    fn mirror(&self) -> PathBuf {
        self.mirrors.join(format!("{SLUG}.git"))
    }

    fn sources(&self) -> GitRunSources {
        GitRunSources::new(self.mirrors.clone(), self.scratch.path().join("scratch"))
    }

    fn refs(&self) -> String {
        git(
            &self.mirror(),
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        )
    }

    /// A commit of the mirror that no branch holds, pinned as verification pins it.
    fn composed(&self) -> String {
        let mirror = self.mirror();
        let tree = git(&mirror, &["rev-parse", &format!("{}^{{tree}}", self.base)]);
        let commit = git(
            &mirror,
            &["commit-tree", &tree, "-p", &self.base, "-m", "composed"],
        );
        git(
            &mirror,
            &["update-ref", "refs/olympus/verify/run/composed", &commit],
        );
        commit
    }

    /// Clones the bundle as an agent Job does and returns the `HEAD` of the clone.
    async fn checkout(&self, bytes: &[u8], sha: &str, name: &str) -> String {
        let bundle = self.scratch.path().join(format!("{name}.bundle"));
        std::fs::write(&bundle, bytes).expect("write the bundle");
        let dir = self.scratch.path().join(name);
        // `git` is found as the test process finds it.
        #[allow(clippy::disallowed_methods)]
        let path = std::env::var("PATH").ok();
        GitJobWorkspace::default()
            .with_search_path(path)
            .clone_bundle(&bundle, &dir, sha)
            .await
            .expect("clone the bundle");
        git(&dir, &["rev-parse", "HEAD"])
    }
}

#[tokio::test]
async fn bundle_checks_out_the_commit() {
    let repo = Repo::new().await;
    let composed = repo.composed();
    let refs = repo.refs();
    let sources = repo.sources();

    for (sha, name) in [(&repo.base, "base"), (&composed, "composed")] {
        let bytes = sources
            .commit_bundle(SLUG, sha)
            .await
            .expect("bundle the commit");
        assert_eq!(&repo.checkout(&bytes, sha, name).await, sha);
        // No `olympus/bundle/` ref or any other one is left.
        assert_eq!(repo.refs(), refs, "{name}");
    }

    // Two calls for one commit do not get in the way of each other.
    let (first, second) = tokio::join!(
        sources.commit_bundle(SLUG, &composed),
        sources.commit_bundle(SLUG, &composed)
    );
    first.expect("the first bundle");
    second.expect("the second bundle");
    assert_eq!(repo.refs(), refs);

    let unknown = sources.commit_bundle(SLUG, &"a".repeat(40)).await;
    assert!(unknown.is_err(), "an unknown commit was bundled");
    assert_eq!(repo.refs(), refs);
}

#[tokio::test]
async fn sources_read_the_mirror_and_keep_scratch_files() {
    let repo = Repo::new().await;
    let sources = repo.sources();

    let (reader, instructions) = sources.repo(SLUG);
    assert!(reader.has_commit(&repo.base).await.expect("has commit"));
    assert_eq!(
        reader
            .path_fact(&repo.base, "src/lib.rs")
            .await
            .expect("a path fact"),
        PathFact::File { lines: 2 }
    );
    let agents = instructions
        .agents_md(&repo.base)
        .await
        .expect("read the instructions")
        .expect("an AGENTS.md");
    assert_eq!(agents.content, "rules\n");

    let path = sources.scratch_path("step.bundle");
    assert!(
        path.starts_with(repo.scratch.path().join("scratch")),
        "{path:?}"
    );
    sources
        .write_scratch(&path, b"bytes")
        .await
        .expect("write scratch");
    assert_eq!(
        sources.read_scratch(&path).await.expect("read scratch"),
        b"bytes"
    );
    sources.remove_scratch(&path).await;
    assert!(!path.exists());
    assert!(sources.read_scratch(&path).await.is_err());
}

#[tokio::test]
async fn transcript_facts() {
    let repo = Repo::new().await;
    let lines: Vec<String> = MALFORMED.lines().map(str::to_owned).collect();
    let now: DateTime<Utc> = "2026-12-14T10:00:00Z".parse().expect("an instant");

    let facts = repo.sources().transcript(&lines, "claude-requested", now);

    assert_eq!(facts.turns.len(), 3);
    assert_eq!(facts.malformed_lines, 1);
    assert_eq!(facts.resolved_model.name, "claude-sonnet-5");
    assert_eq!(facts.resolved_model.source, ModelSource::Stream);
    assert_eq!(
        facts.usage,
        Usage::Reported {
            input_tokens: 3000,
            output_tokens: 500,
            cache_read_tokens: Some(1200),
            cache_write_tokens: Some(300),
        }
    );

    let empty = repo.sources().transcript(&[], "claude-requested", now);
    assert!(empty.turns.is_empty());
    assert_eq!(empty.resolved_model.name, "claude-requested");
    assert_eq!(empty.resolved_model.source, ModelSource::Requested);
}

/// What a push would send is read as it is. A bundle is compressed, so a scan of one finds
/// nothing, and `commit_bundle` must not pass a range off as one.
#[tokio::test]
async fn pushed_content_is_read_uncompressed_and_a_range_is_no_bundle() {
    let repo = Repo::new().await;
    let work = repo.scratch.path().join("work");
    let mirror = repo.mirror();
    git(
        repo.scratch.path(),
        &["clone", "--quiet", mirror.to_str().expect("a path"), "work"],
    );
    std::fs::write(work.join("removed-later.txt"), "content-marker\n").expect("write a file");
    git(&work, &["add", "--all"]);
    git(&work, &["commit", "--quiet", "--message", "message-marker"]);
    git(&work, &["rm", "--quiet", "removed-later.txt"]);
    git(&work, &["commit", "--quiet", "--message", "remove it"]);
    let head = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &[
            "push",
            "--quiet",
            "origin",
            "HEAD:refs/olympus/verify/run/pushed",
        ],
    );
    let refs = repo.refs();
    let sources = repo.sources();

    let content = sources
        .pushed_content(SLUG, &repo.base, &head)
        .await
        .expect("the content of the push");

    let text = String::from_utf8_lossy(&content);
    for marker in ["content-marker", "message-marker", "removed-later.txt"] {
        assert!(text.contains(marker), "{marker} is not in the content");
    }
    let range = format!("{}..{head}", repo.base);
    let bundled = sources.commit_bundle(SLUG, &range).await;
    assert!(bundled.is_err(), "a range was answered as a bundle");
    assert_eq!(repo.refs(), refs);
}

/// The files left below the scratch directory of the sources.
fn scratch_files(repo: &Repo) -> Vec<PathBuf> {
    match std::fs::read_dir(repo.scratch.path().join("scratch")) {
        Ok(entries) => entries
            .map(|entry| entry.expect("a directory entry").path())
            .collect(),
        Err(_) => Vec::new(),
    }
}

#[tokio::test]
async fn oversized_commit_bundle_is_refused() {
    let repo = Repo::new().await;
    let composed = repo.composed();
    let refs = repo.refs();
    let sources = repo.sources().with_limits(16, 1 << 20);

    let bundled = sources.commit_bundle(SLUG, &composed).await;

    assert!(
        matches!(bundled, Err(WorktreeGitError::BundleTooLarge(_))),
        "a bundle above the limit was answered: {:?}",
        bundled.map(|bytes| bytes.len())
    );
    assert_eq!(repo.refs(), refs, "a bundle ref remains");
    assert_eq!(scratch_files(&repo), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn oversized_push_listing_is_refused() {
    let repo = Repo::new().await;
    let composed = repo.composed();
    let refs = repo.refs();
    // The listing of one commit is longer than 16 bytes.
    let sources = repo.sources().with_limits(1 << 20, 16);

    let content = sources.pushed_content(SLUG, &repo.base, &composed).await;

    assert!(
        matches!(content, Err(WorktreeGitError::BundleTooLarge(_))),
        "a listing above the limit was read: {:?}",
        content.map(|bytes| bytes.len())
    );
    assert_eq!(repo.refs(), refs);
    assert_eq!(scratch_files(&repo), Vec::<PathBuf>::new());
}
