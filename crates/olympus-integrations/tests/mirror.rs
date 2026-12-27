//! Acceptance tests for the repository mirror and the source revision resolver (AC-02, T2).
//!
//! The tests run the real `git` binary against temporary repositories. The resolver tests also
//! need a disposable PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`).

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use olympus_app::worktrees::mirror::{
    MirrorError, MirrorSourceRevision, RepositoryMirror, SourceRevisionResolver,
};
use olympus_domain::ids::ProjectId;
use olympus_integrations::{mirror::GitMirror, settings::WorktreeSettings};
use olympus_postgres::workflow::role_branch::PgRoleBranches;
use olympus_testkit::{
    ManualClock, TestDb,
    fixtures::insert_project,
    git::{GitDir, block_readers, require_git, temp_git_repo},
    new_id,
};
use sqlx::types::chrono::DateTime;
use tempfile::TempDir;

const SLUG: &str = "mirror-project";

/// Runs `git` in `dir` without the host configuration and returns its trimmed output.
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

fn commit(dir: &Path, name: &str) -> String {
    std::fs::write(dir.join(name), name).expect("write a file");
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "--quiet", "--message", name]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A source repository, the two volume directories and the adapter under test.
struct Fixture {
    scratch: TempDir,
    settings: WorktreeSettings,
    source: GitDir,
    base: String,
    mirror: GitMirror,
}

impl Fixture {
    fn new() -> Self {
        require_git();
        let scratch = TempDir::new().expect("create a scratch directory");
        let files = scratch.path().join("files");
        std::fs::create_dir_all(&files).expect("create the source files directory");
        std::fs::write(files.join("README.md"), "fixture\n").expect("write a source file");
        let (source, base) = temp_git_repo(&files);
        let settings = WorktreeSettings {
            repo_cache: scratch.path().join("cache"),
            worktree_root: scratch.path().join("worktrees"),
            bundle_max_bytes: 209_715_200,
        };
        std::fs::create_dir_all(&settings.repo_cache).expect("create the cache directory");
        std::fs::create_dir_all(&settings.worktree_root).expect("create the worktree root");
        let mirror = GitMirror::new(&settings);
        Self {
            scratch,
            settings,
            source,
            base,
            mirror,
        }
    }

    fn work_tree(&self) -> PathBuf {
        self.source
            .path
            .parent()
            .expect("the .git directory has a parent")
            .to_path_buf()
    }

    fn url(&self) -> String {
        self.work_tree().to_string_lossy().into_owned()
    }

    fn mirror_dir(&self) -> PathBuf {
        self.settings.repo_cache.join(format!("{SLUG}.git"))
    }

    fn cache_entries(&self) -> usize {
        std::fs::read_dir(&self.settings.repo_cache)
            .expect("read the cache directory")
            .count()
    }

    fn source_branch(&self) -> String {
        git(&self.work_tree(), &["symbolic-ref", "--short", "HEAD"])
    }
}

#[tokio::test]
async fn fetch_creates_bare_mirror() {
    let f = Fixture::new();

    let head = f
        .mirror
        .fetch(SLUG, &f.url())
        .await
        .expect("fetch the source");

    assert_eq!(head.sha, f.base);
    assert_eq!(head.branch, f.source_branch());
    let mirror = f.mirror_dir();
    assert_eq!(git(&mirror, &["rev-parse", "--is-bare-repository"]), "true");
    assert_eq!(
        git(
            &mirror,
            &["rev-parse", &format!("refs/remotes/origin/{}", head.branch)]
        ),
        f.base
    );
    let config = std::fs::read_to_string(mirror.join("config")).expect("read the mirror config");
    assert!(
        !config.contains(&f.url()),
        "the remote URL is not stored: {config}"
    );
    let local = f
        .mirror
        .default_head(SLUG)
        .await
        .expect("read the head")
        .expect("the mirror has a head");
    assert_eq!((local.branch, local.sha), (head.branch, f.base.clone()));
}

#[tokio::test]
async fn fetch_follows_new_commits_and_prunes_deleted_branches() {
    let f = Fixture::new();
    git(&f.work_tree(), &["branch", "feature"]);
    f.mirror.fetch(SLUG, &f.url()).await.expect("first fetch");
    git(
        &f.mirror_dir(),
        &["rev-parse", "refs/remotes/origin/feature"],
    );

    git(&f.work_tree(), &["branch", "-D", "feature"]);
    let next = commit(&f.work_tree(), "next.txt");
    let head = f.mirror.fetch(SLUG, &f.url()).await.expect("second fetch");

    assert_eq!(head.sha, next);
    assert_eq!(
        git(
            &f.mirror_dir(),
            &["for-each-ref", "refs/remotes/origin/feature"]
        ),
        "",
        "a deleted upstream branch is pruned"
    );
}

#[tokio::test]
async fn fetch_keeps_role_branches() {
    let f = Fixture::new();
    f.mirror.fetch(SLUG, &f.url()).await.expect("first fetch");
    let role_ref = "refs/heads/olympus/fixture-1-00000000-developer";
    git(&f.mirror_dir(), &["update-ref", role_ref, &f.base]);

    commit(&f.work_tree(), "next.txt");
    f.mirror.fetch(SLUG, &f.url()).await.expect("second fetch");

    assert_eq!(git(&f.mirror_dir(), &["rev-parse", role_ref]), f.base);
}

#[tokio::test]
async fn fetch_tracks_non_main_default_branch() {
    let f = Fixture::new();
    f.mirror.fetch(SLUG, &f.url()).await.expect("first fetch");

    git(&f.work_tree(), &["switch", "--quiet", "--create", "trunk"]);
    let next = commit(&f.work_tree(), "trunk.txt");
    let head = f.mirror.fetch(SLUG, &f.url()).await.expect("second fetch");

    assert_eq!((head.branch.as_str(), head.sha.as_str()), ("trunk", &*next));
    let local = f
        .mirror
        .default_head(SLUG)
        .await
        .expect("read the head")
        .expect("the mirror has a head");
    assert_eq!(
        (local.branch.as_str(), local.sha.as_str()),
        ("trunk", &*next)
    );
}

#[tokio::test]
async fn fetch_rejects_credentials_and_bad_remote() {
    let f = Fixture::new();

    for url in [
        "https://user:x@host/r",
        "-x",
        "ssh://h/r",
        "git://h/r",
        "relative/path",
    ] {
        let result = f.mirror.fetch(SLUG, url).await;
        assert!(
            matches!(result, Err(MirrorError::InvalidRemote)),
            "{url} is an invalid remote"
        );
    }
    assert_eq!(f.cache_entries(), 0, "no mirror is created");
}

#[tokio::test]
async fn empty_repository_has_no_default_branch() {
    let f = Fixture::new();
    let empty = f.scratch.path().join("empty.git");
    std::fs::create_dir_all(&empty).expect("create a directory");
    git(&empty, &["init", "--quiet", "--bare"]);

    let result = f.mirror.fetch(SLUG, &empty.to_string_lossy()).await;

    assert!(matches!(result, Err(MirrorError::NoDefaultBranch)));
}

#[tokio::test]
async fn invalid_slug_rejected() {
    let f = Fixture::new();

    for slug in ["../x", "A", ""] {
        assert!(
            matches!(
                f.mirror.fetch(slug, &f.url()).await,
                Err(MirrorError::InvalidSlug)
            ),
            "fetch refuses {slug:?}"
        );
        assert!(
            matches!(
                f.mirror.default_head(slug).await,
                Err(MirrorError::InvalidSlug)
            ),
            "default_head refuses {slug:?}"
        );
    }
    assert_eq!(f.cache_entries(), 0, "nothing is created");
    assert!(!f.scratch.path().join("x.git").exists(), "no escape");
}

#[tokio::test]
async fn fetch_times_out() {
    let f = Fixture::new();
    f.mirror.fetch(SLUG, &f.url()).await.expect("fetch");
    // The second fetch cannot finish: `git` on the existing mirror never gets past its config.
    block_readers(&f.mirror_dir().join("config"));
    let mirror = GitMirror::new(&f.settings).with_timeout(Duration::from_secs(1));

    let result = tokio::time::timeout(Duration::from_secs(30), mirror.fetch(SLUG, &f.url()))
        .await
        .expect("the fetch ends by its own time limit");

    assert!(matches!(result, Err(MirrorError::Timeout)));
}

#[tokio::test]
async fn resolver_returns_default_branch_head() {
    let f = Fixture::new();
    let db = TestDb::fresh().await;
    let project = insert_project(&db, SLUG).await;
    let unfetched = insert_project(&db, "never-fetched").await;
    let now = DateTime::from_timestamp(1_790_000_000, 0).expect("a valid instant");
    let ledger = Arc::new(PgRoleBranches::new(
        db.app.clone(),
        Arc::new(ManualClock::new(now)),
    ));
    let resolver = MirrorSourceRevision::new(ledger, Arc::new(GitMirror::new(&f.settings)));

    for id in [project, unfetched] {
        sqlx::query("INSERT INTO olympus.project_repository (project_id, repository, ci_workflow, updated_at) VALUES ($1, 'Fixture/Mirror', 'ci.yml', now())")
            .bind(id.0)
            .execute(&db.app)
            .await
            .expect("bind the repository");
    }
    f.mirror.fetch(SLUG, &f.url()).await.expect("fetch");
    let unbound = resolver.resolve(project).await.expect("resolve");
    assert_eq!(
        unbound, None,
        "a mirror not bound to the repository is not used"
    );
    // What a completed `fetch_github` records for the repository it fetched.
    std::fs::write(
        f.mirror_dir().join("olympus-fetch-repository"),
        "fixture/mirror",
    )
    .expect("bind the mirror");
    let first = resolver.resolve(project).await.expect("resolve");
    assert_eq!(first.as_deref(), Some(f.base.as_str()));

    let next = commit(&f.work_tree(), "next.txt");
    let unchanged = resolver.resolve(project).await.expect("resolve");
    assert_eq!(
        unchanged.as_deref(),
        Some(f.base.as_str()),
        "unchanged until the next fetch"
    );
    f.mirror.fetch(SLUG, &f.url()).await.expect("second fetch");
    let moved = resolver.resolve(project).await.expect("resolve");
    assert_eq!(moved.as_deref(), Some(next.as_str()));

    std::fs::remove_dir_all(f.work_tree()).expect("remove the source");
    let offline = resolver.resolve(project).await.expect("resolve");
    assert_eq!(
        offline.as_deref(),
        Some(next.as_str()),
        "the resolver needs no network"
    );

    let no_mirror = resolver.resolve(unfetched).await.expect("resolve");
    assert_eq!(no_mirror, None);
    let unknown = resolver
        .resolve(ProjectId::from_uuid(new_id()))
        .await
        .expect("resolve");
    assert_eq!(unknown, None);
}
