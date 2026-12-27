//! Acceptance tests for pinned role worktrees and role-owned branches (AC-02, T2).
//!
//! Each test runs the real `git` binary against temporary repositories and a disposable
//! PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`). The user checkout is a separate repository that
//! Olympus is never told about.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use olympus_app::{
    execution::AdapterError,
    worktrees::{
        mirror::{MirrorError, RepositoryMirror},
        ports::{
            BranchLedgerError, DirState, NewRoleBranch, RoleBranchRow, RoleBranches,
            RunWorkspaceFacts, WorktreeGitError, WorktreeRepository,
        },
        roles::{HeadLimits, RoleWorktree, RoleWorktreeSpec, RoleWorktrees, WorktreeError},
    },
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    workflow::{
        role_branch::branch_name,
        roles::Role,
        scope::{ScopeRules, ScopeViolation},
    },
};
use olympus_integrations::{
    mirror::GitMirror,
    settings::{SettingsError, WorktreeSettings},
    worktrees::GitWorktrees,
};
use olympus_postgres::workflow::role_branch::PgRoleBranches;
use olympus_testkit::{
    ManualClock, TestDb,
    fixtures::insert_ready_steps,
    git::{GitDir, block_readers, require_git, temp_git_repo},
    new_id,
};
use sqlx::types::chrono::DateTime;
use tempfile::TempDir;

const TASK_KEY: &str = "FIXTURE-1";
const BUNDLE_LIMIT: u64 = 209_715_200;

const SOURCE_FILES: [(&str, &str); 4] = [
    ("README.md", "fixture project\n"),
    ("src/lib.rs", "pub fn answer() -> u32 {\n    42\n}\n"),
    (
        "src/helper.rs",
        "pub fn helper() -> u32 {\n    7\n}\npub fn other() -> u32 {\n    8\n}\n",
    ),
    (
        "tests/acceptance/existing.rs",
        "#[test]\nfn existing() {}\n",
    ),
];

fn actor() -> Actor {
    Actor::Orchestrator("t2-test".to_owned())
}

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

fn head_of(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

fn write(dir: &Path, path: &str, content: &str) {
    let target = dir.join(path);
    std::fs::create_dir_all(target.parent().expect("a file has a parent"))
        .expect("create a directory");
    std::fs::write(target, content).expect("write a file");
}

/// Commits everything in `dir` and returns the new commit.
fn commit_all(dir: &Path) -> String {
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "--quiet", "--message", "role work"]);
    head_of(dir)
}

fn commit_file(dir: &Path, path: &str, content: &str) -> String {
    write(dir, path, content);
    commit_all(dir)
}

/// Recursive listing: relative paths and file bytes. Symlinks are listed, not followed.
fn listing(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn list(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("read a directory") {
            let entry = entry.expect("directory entry");
            let path = entry.path();
            let name = path
                .strip_prefix(root)
                .expect("path under the root")
                .to_string_lossy()
                .into_owned();
            let kind = entry.file_type().expect("entry type");
            if kind.is_dir() {
                out.insert(format!("{name}/"), Vec::new());
                list(root, &path, out);
            } else if kind.is_symlink() {
                let link = std::fs::read_link(&path).expect("read a symlink");
                out.insert(name, link.to_string_lossy().into_owned().into_bytes());
            } else {
                out.insert(name, std::fs::read(&path).expect("read a file"));
            }
        }
    }
    let mut out = BTreeMap::new();
    list(root, root, &mut out);
    out
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).expect("canonicalize an existing path")
}

fn refused<T>(result: Result<T, WorktreeError>) -> WorktreeError {
    match result {
        Ok(_) => panic!("the operation must be refused"),
        Err(error) => error,
    }
}

/// A fresh database, a fetched mirror, one run pinned to the source commit and the adapters.
struct Fixture {
    db: TestDb,
    scratch: TempDir,
    settings: WorktreeSettings,
    source: GitDir,
    user: GitDir,
    slug: String,
    base: String,
    project: ProjectId,
    run: RunId,
    mirror: GitMirror,
    worktrees: RoleWorktrees,
}

impl Fixture {
    async fn new() -> Self {
        require_git();
        let db = TestDb::fresh().await;
        let scratch = TempDir::new().expect("create a scratch directory");
        let files = scratch.path().join("files");
        for (path, content) in SOURCE_FILES {
            write(&files, path, content);
        }
        let (source, base) = temp_git_repo(&files);
        let (user, _) = temp_git_repo(&files);
        let settings = WorktreeSettings {
            repo_cache: scratch.path().join("cache"),
            worktree_root: scratch.path().join("worktrees"),
            bundle_max_bytes: BUNDLE_LIMIT,
        };
        std::fs::create_dir_all(&settings.repo_cache).expect("create the cache directory");
        std::fs::create_dir_all(&settings.worktree_root).expect("create the worktree root");

        let steps = insert_ready_steps(&db, 1, fixed_now()).await;
        let (run, project, slug): (String, String, String) = sqlx::query_as(
            "SELECT s.run_id::text, s.project_id::text, p.slug FROM olympus.step s \
             JOIN olympus.project p ON p.id = s.project_id WHERE s.id = $1",
        )
        .bind(steps[0].as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("read the fixture run");
        let run: RunId = run.parse().expect("run id");
        let project: ProjectId = project.parse().expect("project id");

        let mirror = GitMirror::new(&settings);
        let ledger = ledger(&db);
        let worktrees = RoleWorktrees::new(ledger, Arc::new(GitWorktrees::new(&settings)));
        let fixture = Self {
            db,
            scratch,
            settings,
            source,
            user,
            slug,
            base,
            project,
            run,
            mirror,
            worktrees,
        };
        fixture.fetch().await;
        fixture.set_source_revision(&fixture.base).await;
        fixture
    }

    async fn fetch(&self) {
        self.mirror
            .fetch(&self.slug, &self.source_tree().to_string_lossy())
            .await
            .expect("fetch the mirror");
    }

    async fn set_source_revision(&self, sha: &str) {
        sqlx::query("UPDATE olympus.run SET source_revision = $1 WHERE id = $2")
            .bind(sha)
            .bind(self.run.as_uuid())
            .execute(&self.db.admin)
            .await
            .expect("pin the run source revision");
    }

    async fn set_task_key(&self, key: &str) {
        sqlx::query(
            "UPDATE olympus.task SET task_key = $1 \
             WHERE id = (SELECT task_id FROM olympus.run WHERE id = $2)",
        )
        .bind(key)
        .bind(self.run.as_uuid())
        .execute(&self.db.admin)
        .await
        .expect("change the task key");
    }

    fn trees(&self) -> GitWorktrees {
        GitWorktrees::new(&self.settings)
    }

    fn source_tree(&self) -> PathBuf {
        self.source
            .path
            .parent()
            .expect("the .git directory has a parent")
            .to_path_buf()
    }

    fn user_tree(&self) -> PathBuf {
        self.user
            .path
            .parent()
            .expect("the .git directory has a parent")
            .to_path_buf()
    }

    fn mirror_dir(&self) -> PathBuf {
        self.settings.repo_cache.join(format!("{}.git", self.slug))
    }

    fn dir(&self, role: Role) -> PathBuf {
        self.settings
            .worktree_root
            .join(format!("{}-{}", self.run, role.as_str()))
    }

    fn branch(&self, role: Role) -> String {
        branch_name(TASK_KEY, self.run, role).expect("the role has a branch")
    }

    fn spec(&self, role: Role, base: &str) -> RoleWorktreeSpec {
        RoleWorktreeSpec {
            project_id: self.project,
            run_id: self.run,
            role,
            base_revision: base.to_owned(),
        }
    }

    async fn create(&self, role: Role) -> RoleWorktree {
        self.worktrees
            .create(&actor(), &self.spec(role, &self.base))
            .await
            .expect("create the role worktree")
    }

    async fn record(&self, wt: &RoleWorktree) -> Result<i32, WorktreeError> {
        self.worktrees
            .record_head(&actor(), wt, &ScopeRules::default_acceptance())
            .await
            .map(|record| record.files_changed)
    }

    /// The paths of `git worktree list`, the bare mirror included.
    fn registered(&self) -> Vec<PathBuf> {
        git(&self.mirror_dir(), &["worktree", "list", "--porcelain"])
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from)
            .collect()
    }

    fn role_refs(&self) -> String {
        git(&self.mirror_dir(), &["for-each-ref", "refs/heads/olympus"])
    }

    fn branch_tip(&self, branch: &str) -> String {
        git(
            &self.mirror_dir(),
            &["rev-parse", &format!("refs/heads/{branch}")],
        )
    }

    /// `(role, branch, base_sha)` of every role branch row of the project.
    async fn rows(&self) -> Vec<(String, String, String)> {
        sqlx::query_as(
            "SELECT role, branch, base_sha FROM olympus.role_branch \
             WHERE project_id = $1 ORDER BY role, branch",
        )
        .bind(self.project.as_uuid())
        .fetch_all(&self.db.admin)
        .await
        .expect("read the role branch rows")
    }

    /// `(head_sha, files_changed, recorded_by)` of the run's role, oldest first.
    async fn heads(&self, role: Role) -> Vec<(String, i32, String)> {
        sqlx::query_as(
            "SELECT h.head_sha, h.files_changed, h.recorded_by FROM olympus.role_branch_head h \
             JOIN olympus.role_branch b ON b.id = h.role_branch_id \
             WHERE b.run_id = $1 AND b.role = $2 ORDER BY h.seq",
        )
        .bind(self.run.as_uuid())
        .bind(role.as_str())
        .fetch_all(&self.db.admin)
        .await
        .expect("read the head rows")
    }

    async fn audit_count(&self, event: &str) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM olympus.audit_event WHERE project_id = $1 AND event_name = $2",
        )
        .bind(self.project.as_uuid())
        .bind(event)
        .fetch_one(&self.db.admin)
        .await
        .expect("count audit events")
    }

    /// Acts as an agent Job: clones the bundle of the worktree into a new directory.
    async fn agent_clone(&self, wt: &RoleWorktree) -> PathBuf {
        let name = new_id().simple().to_string();
        let bundle = self.scratch.path().join(format!("{name}-in.bundle"));
        let size = self
            .worktrees
            .create_bundle(wt, &bundle)
            .await
            .expect("create the bundle");
        assert_eq!(
            size,
            std::fs::metadata(&bundle).expect("the bundle exists").len()
        );
        let clone = self.scratch.path().join(format!("{name}-clone"));
        git(
            self.scratch.path(),
            &[
                "clone",
                "--quiet",
                &bundle.to_string_lossy(),
                &clone.to_string_lossy(),
            ],
        );
        clone
    }

    /// Bundles the commits of an agent clone above `start`.
    fn agent_bundle(&self, clone: &Path, start: &str) -> PathBuf {
        let out = self
            .scratch
            .path()
            .join(format!("{}-out.bundle", new_id().simple()));
        git(
            clone,
            &[
                "bundle",
                "create",
                &out.to_string_lossy(),
                "HEAD",
                &format!("^{start}"),
            ],
        );
        out
    }
}

fn fixed_now() -> DateTime<sqlx::types::chrono::Utc> {
    DateTime::from_timestamp(1_790_000_000, 0).expect("a valid instant")
}

fn ledger(db: &TestDb) -> Arc<PgRoleBranches> {
    Arc::new(PgRoleBranches::new(
        db.app.clone(),
        Arc::new(ManualClock::new(fixed_now())),
    ))
}

#[tokio::test]
async fn creates_separate_worktrees_from_pinned_base() {
    let f = Fixture::new().await;

    let dev = f.create(Role::Developer).await;
    let qa = f.create(Role::Qa).await;

    assert_ne!(dev.path, qa.path);
    for (wt, role) in [(&dev, Role::Developer), (&qa, Role::Qa)] {
        assert_eq!(wt.role, role);
        assert_eq!(wt.run_id, f.run);
        assert_eq!(wt.project_id, f.project);
        assert_eq!(wt.base_sha, f.base);
        assert_eq!(wt.branch, f.branch(role));
        assert!(wt.branch.starts_with("olympus/fixture-1-"));
        assert_eq!(canonical(&wt.path), canonical(&f.dir(role)));
        assert_eq!(head_of(&wt.path), f.base);
        assert_eq!(
            git(&wt.path, &["symbolic-ref", "--short", "HEAD"]),
            wt.branch
        );
    }
    println!(
        "git worktree list:\n{}",
        git(&f.mirror_dir(), &["worktree", "list"])
    );
    let mut registered: Vec<PathBuf> = f.registered().iter().map(|p| canonical(p)).collect();
    registered.sort();
    let mut expected = vec![
        canonical(&f.mirror_dir()),
        canonical(&dev.path),
        canonical(&qa.path),
    ];
    expected.sort();
    assert_eq!(registered, expected, "only the two role worktrees exist");
    assert_eq!(
        f.rows().await,
        vec![
            (
                "developer".to_owned(),
                f.branch(Role::Developer),
                f.base.clone()
            ),
            ("qa".to_owned(), f.branch(Role::Qa), f.base.clone()),
        ]
    );
    assert_eq!(f.audit_count("worktree.role_branch.created").await, 2);
    let payload: (String, String, String, String) = sqlx::query_as(
        "SELECT payload->>'run_id', payload->>'branch', payload->>'base_sha', \
         payload->>'schema_version' FROM olympus.audit_event \
         WHERE project_id = $1 AND payload->>'role' = 'developer'",
    )
    .bind(f.project.as_uuid())
    .fetch_one(&f.db.admin)
    .await
    .expect("read the created event");
    assert_eq!(
        payload,
        (
            f.run.to_string(),
            f.branch(Role::Developer),
            f.base.clone(),
            "1".to_owned()
        )
    );
}

#[tokio::test]
async fn zero_writes_to_user_checkout() {
    let f = Fixture::new().await;
    let user_before = listing(&f.user_tree());
    let source_before = listing(&f.source_tree());

    f.fetch().await;
    let dev = f.create(Role::Developer).await;
    let qa = f.create(Role::Qa).await;
    commit_file(&qa.path, "tests/acceptance/login.rs", "// check\n");
    f.record(&qa).await.expect("record the QA head");
    let clone = f.agent_clone(&dev).await;
    commit_file(&clone, "src/new.rs", "// work\n");
    let bundle = f.agent_bundle(&clone, &f.base);
    f.worktrees
        .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
        .await
        .expect("import the developer work");
    f.worktrees.remove(&dev).await.expect("remove developer");
    f.worktrees.remove(&qa).await.expect("remove qa");

    assert_eq!(listing(&f.user_tree()), user_before, "user checkout");
    assert_eq!(listing(&f.source_tree()), source_before, "source");
}

#[tokio::test]
async fn rejects_non_bare_cache() {
    let f = Fixture::new().await;
    let other = "not-bare";
    let dir = f.settings.repo_cache.join(format!("{other}.git"));
    std::fs::create_dir_all(&dir).expect("create a directory");
    git(&dir, &["init", "--quiet"]);
    let before = listing(&dir);

    let result = f
        .mirror
        .fetch(other, &f.source_tree().to_string_lossy())
        .await;

    assert!(matches!(result, Err(MirrorError::NotBareRepository(_))));
    assert_eq!(listing(&dir), before, "the directory is not touched");
    assert!(
        matches!(
            f.trees().has_commit(other, &f.base).await,
            Err(WorktreeGitError::Git(_))
        ),
        "a mirror that is not bare is a git error"
    );
}

#[tokio::test]
async fn concurrent_edits_do_not_cross() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let qa = f.create(Role::Qa).await;

    std::thread::scope(|scope| {
        let dev_path = dev.path.as_path();
        let qa_path = qa.path.as_path();
        scope.spawn(move || {
            for i in 0..20 {
                commit_file(dev_path, &format!("src/dev_{i}.rs"), "// dev\n");
            }
        });
        scope.spawn(move || {
            for i in 0..20 {
                commit_file(qa_path, &format!("tests/acceptance/qa_{i}.rs"), "// qa\n");
            }
        });
    });

    for (wt, prefix) in [(&dev, "src/dev_"), (&qa, "tests/acceptance/qa_")] {
        let range = format!("{}..{}", f.base, wt.branch);
        let changed = git(&f.mirror_dir(), &["diff", "--name-only", &range]);
        assert_eq!(changed.lines().count(), 20, "{changed}");
        assert!(
            changed.lines().all(|path| path.starts_with(prefix)),
            "{changed}"
        );
        assert_eq!(f.record(wt).await.expect("record the head"), 20);
    }
}

#[tokio::test]
async fn wrong_base_rejected() {
    let f = Fixture::new().await;

    let missing = "f".repeat(40);
    f.set_source_revision(&missing).await;
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &missing))
            .await,
    );
    assert!(
        matches!(&error, WorktreeError::UnknownBase(sha) if *sha == missing),
        "{error:?}"
    );

    let c1 = f.base.clone();
    let c2 = commit_file(&f.source_tree(), "second.txt", "second\n");
    f.fetch().await;
    f.set_source_revision(&c2).await;
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &c1))
            .await,
    );
    assert!(
        matches!(&error, WorktreeError::WrongBase { run, requested } if *run == c2 && *requested == c1),
        "{error:?}"
    );

    assert!(listing(&f.settings.worktree_root).is_empty());
    assert!(f.rows().await.is_empty());
}

#[tokio::test]
async fn qa_may_add_acceptance_checks() {
    let f = Fixture::new().await;
    let qa = f.create(Role::Qa).await;
    let head = commit_file(&qa.path, "tests/acceptance/login.rs", "// check\n");

    let record = f
        .worktrees
        .record_head(&actor(), &qa, &ScopeRules::default_acceptance())
        .await
        .expect("record the QA head");
    assert_eq!(record.head_sha, head);
    assert_eq!(record.files_changed, 1);
    assert!(record.recorded);
    let again = f
        .worktrees
        .record_head(&actor(), &qa, &ScopeRules::default_acceptance())
        .await
        .expect("record the same head again");
    assert!(!again.recorded, "the head is already stored");
    assert_eq!(again.role_branch_id, record.role_branch_id);

    assert_eq!(
        f.heads(Role::Qa).await,
        vec![(head, 1, actor().as_history_string())]
    );
}

#[tokio::test]
async fn qa_rejected_outside_scope() {
    let f = Fixture::new().await;
    let qa = f.create(Role::Qa).await;
    commit_file(&qa.path, "src/lib.rs", "// changed by QA\n");

    let error = refused(f.record(&qa).await);

    assert!(
        matches!(&error, WorktreeError::Scope(violations)
            if *violations == vec![ScopeViolation::QaTouchedOutsideScope("src/lib.rs".to_owned())]),
        "{error:?}"
    );
    assert!(f.heads(Role::Qa).await.is_empty());
}

#[tokio::test]
async fn developer_cannot_touch_qa_paths() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let qa = f.create(Role::Qa).await;
    commit_file(&qa.path, "tests/acceptance/login.rs", "// check\n");
    f.record(&qa).await.expect("record the QA head");
    let qa_heads = f.heads(Role::Qa).await;

    let existing = "tests/acceptance/existing.rs";
    let moved = "tests/acceptance/helper.rs";
    for (case, path) in [
        ("modify", existing),
        ("delete", existing),
        ("rename", moved),
    ] {
        git(&dev.path, &["reset", "--quiet", "--hard", &f.base]);
        match case {
            "modify" => write(&dev.path, existing, "// weakened\n"),
            "delete" => {
                std::fs::remove_file(dev.path.join(existing)).expect("delete the check");
            }
            _ => {
                git(&dev.path, &["mv", "src/helper.rs", moved]);
            }
        }
        commit_all(&dev.path);

        let error = refused(f.record(&dev).await);

        assert!(
            matches!(&error, WorktreeError::Scope(violations)
                if *violations == vec![ScopeViolation::DeveloperTouchedQaPath(path.to_owned())]),
            "{case}: {error:?}"
        );
    }

    assert!(f.heads(Role::Developer).await.is_empty());
    assert_eq!(f.heads(Role::Qa).await, qa_heads);
}

#[tokio::test]
async fn fallback_does_not_change_pin() {
    let f = Fixture::new().await;
    f.create(Role::Developer).await;
    let c2 = commit_file(&f.source_tree(), "second.txt", "second\n");
    f.fetch().await;
    f.set_source_revision(&c2).await;
    let rows = f.rows().await;
    let refs = f.role_refs();

    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &c2))
            .await,
    );

    assert!(
        matches!(&error, WorktreeError::BaseConflict { pinned, requested }
            if *pinned == f.base && *requested == c2),
        "{error:?}"
    );
    assert_eq!(f.rows().await, rows);
    assert_eq!(f.role_refs(), refs);
    assert_eq!(head_of(&f.dir(Role::Developer)), f.base);
    assert_eq!(f.audit_count("worktree.role_branch.conflict").await, 1);
    let payload: (String, String, String, String, String) = sqlx::query_as(
        "SELECT payload->>'schema_version', payload->>'run_id', payload->>'role', \
         payload->>'pinned', payload->>'requested' FROM olympus.audit_event \
         WHERE project_id = $1 AND event_name = 'worktree.role_branch.conflict'",
    )
    .bind(f.project.as_uuid())
    .fetch_one(&f.db.admin)
    .await
    .expect("read the conflict event");
    assert_eq!(
        payload,
        (
            "1".to_owned(),
            f.run.to_string(),
            "developer".to_owned(),
            f.base.clone(),
            c2.clone()
        )
    );

    f.set_source_revision(&f.base).await;
    let foreign = f.dir(Role::Qa);
    write(&foreign, "keep.txt", "not an Olympus worktree\n");
    let before = listing(&foreign);
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Qa, &f.base))
            .await,
    );
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    assert_eq!(
        listing(&foreign),
        before,
        "a foreign directory is untouched"
    );
    assert_eq!(f.rows().await, rows, "no QA row");
    assert_eq!(f.role_refs(), refs, "no QA branch");
}

#[tokio::test]
async fn branch_taken_by_other_run() {
    let f = Fixture::new().await;
    let first = f.create(Role::Developer).await;
    let rows = f.rows().await;

    sqlx::query("UPDATE olympus.run SET status = 'succeeded' WHERE id = $1")
        .bind(f.run.as_uuid())
        .execute(&f.db.admin)
        .await
        .expect("finish the first run");
    let text = f.run.to_string();
    let other: RunId = format!("{}{}", &new_id().to_string()[..28], &text[28..])
        .parse()
        .expect("a run id with the same suffix");
    assert_ne!(other, f.run);
    sqlx::query(
        "INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,\
         workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,\
         status,created_by,created_at,updated_at) \
         SELECT $1,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,\
         source_revision,role_policy,budget,route,semantics_version,\
         'running'::olympus.run_status,created_by,created_at,updated_at \
         FROM olympus.run WHERE id = $2",
    )
    .bind(other.as_uuid())
    .bind(f.run.as_uuid())
    .execute(&f.db.admin)
    .await
    .expect("insert the second run");

    let mut spec = f.spec(Role::Developer, &f.base);
    spec.run_id = other;
    let error = refused(f.worktrees.create(&actor(), &spec).await);

    assert!(
        matches!(&error, WorktreeError::BranchTaken(branch) if *branch == first.branch),
        "{error:?}"
    );
    assert!(
        !f.settings
            .worktree_root
            .join(format!("{other}-developer"))
            .exists()
    );
    assert_eq!(f.rows().await, rows, "only the first run owns a row");
    assert_eq!(head_of(&first.path), f.base);
    assert_eq!(
        git(&first.path, &["symbolic-ref", "--short", "HEAD"]),
        first.branch
    );
    assert_eq!(f.branch_tip(&first.branch), f.base);
}

#[tokio::test]
async fn switched_branch_is_a_conflict() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let clone = f.agent_clone(&dev).await;
    commit_file(&clone, "src/new.rs", "// work\n");
    let bundle = f.agent_bundle(&clone, &f.base);
    git(&dev.path, &["switch", "--quiet", "--create", "other"]);

    let error = refused(f.record(&dev).await);
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    let error = refused(
        f.worktrees
            .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
            .await,
    );
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &f.base))
            .await,
    );
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    assert_eq!(f.branch_tip(&dev.branch), f.base);
    assert!(f.heads(Role::Developer).await.is_empty());
}

#[tokio::test]
async fn role_branch_rows_are_immutable() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    commit_file(&dev.path, "src/new.rs", "// work\n");
    f.record(&dev).await.expect("record the head");

    for statement in [
        "UPDATE olympus.role_branch SET base_sha = repeat('b',40)",
        "DELETE FROM olympus.role_branch",
        "UPDATE olympus.role_branch_head SET files_changed = 9",
        "DELETE FROM olympus.role_branch_head",
    ] {
        for (pool, code) in [(&f.db.migrator, "55000"), (&f.db.app, "42501")] {
            let error = sqlx::query(statement)
                .execute(pool)
                .await
                .expect_err("the tables are append-only");
            assert_eq!(
                error.as_database_error().and_then(|e| e.code()).as_deref(),
                Some(code),
                "{statement}: {error}"
            );
        }
    }
}

#[tokio::test]
async fn create_is_idempotent() {
    let f = Fixture::new().await;
    let first = f.create(Role::Developer).await;
    let again = f.create(Role::Developer).await;
    assert_eq!(again.path, first.path);
    assert_eq!(again.branch, first.branch);

    let head = commit_file(&first.path, "src/new.rs", "// work\n");
    f.record(&first).await.expect("record the head");
    let after_work = f.create(Role::Developer).await;

    assert_eq!(after_work.path, first.path);
    assert_eq!(head_of(&after_work.path), head);
    assert_eq!(f.rows().await.len(), 1);
    assert_eq!(f.audit_count("worktree.role_branch.created").await, 1);
}

#[tokio::test]
async fn lost_directory_is_checked_out_again() {
    let f = Fixture::new().await;
    let first = f.create(Role::Developer).await;
    let head = commit_file(&first.path, "src/new.rs", "// work\n");
    f.record(&first).await.expect("record the head");
    std::fs::remove_dir_all(&first.path).expect("lose the directory");

    let again = f.create(Role::Developer).await;

    assert_eq!(again.path, first.path);
    assert_eq!(again.branch, first.branch);
    assert_eq!(again.base_sha, f.base);
    assert_eq!(head_of(&again.path), head);
    assert_eq!(f.rows().await.len(), 1);
}

#[tokio::test]
async fn interrupted_creation_is_completed() {
    let f = Fixture::new().await;
    let branch = f.branch(Role::Developer);
    let dir = format!("{}-developer", f.run);
    f.trees()
        .add(&f.slug, &dir, &branch, Some(&f.base))
        .await
        .expect("add the worktree without a row");
    std::fs::remove_dir_all(f.dir(Role::Developer)).expect("lose the directory");

    let dev = f.create(Role::Developer).await;

    assert_eq!(dev.branch, branch);
    assert_eq!(head_of(&dev.path), f.base);
    assert_eq!(f.rows().await.len(), 1);

    let elsewhere = commit_file(&dev.path, "src/new.rs", "// work\n");
    let qa_branch = f.branch(Role::Qa);
    git(&f.mirror_dir(), &["branch", &qa_branch, &elsewhere]);
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Qa, &f.base))
            .await,
    );
    assert!(
        matches!(error, WorktreeError::Conflict(_)),
        "a branch without a row must be at the base: {error:?}"
    );
    assert_eq!(f.branch_tip(&qa_branch), elsewhere);
    assert_eq!(f.rows().await.len(), 1);
}

#[tokio::test]
async fn rewritten_branch_is_a_conflict() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let recorded = commit_file(&dev.path, "src/new.rs", "// work\n");
    f.record(&dev).await.expect("record the head");
    git(&dev.path, &["reset", "--quiet", "--hard", &f.base]);
    let rewritten = commit_file(&dev.path, "src/other.rs", "// rewritten\n");

    let error = refused(f.record(&dev).await);
    assert!(matches!(error, WorktreeError::NotDescendant), "{error:?}");
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &f.base))
            .await,
    );
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");

    std::fs::remove_dir_all(&dev.path).expect("lose the directory");
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &f.base))
            .await,
    );
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    assert_eq!(f.branch_tip(&dev.branch), rewritten);
    assert_eq!(f.heads(Role::Developer).await.len(), 1);
    assert_eq!(f.heads(Role::Developer).await[0].0, recorded);
}

#[tokio::test]
async fn bundle_roundtrip_preserves_shas() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;

    let clone = f.agent_clone(&dev).await;
    assert_eq!(head_of(&clone), f.base, "before any commit");
    let work = commit_file(&clone, "src/new.rs", "// work\n");
    let bundle = f.agent_bundle(&clone, &f.base);
    let imported = f
        .worktrees
        .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
        .await
        .expect("import the bundle");

    assert_eq!(imported.head_sha, work);
    assert_eq!(imported.mirror_dir, f.trees().mirror_dir(&f.slug));
    let paths: Vec<&str> = imported.changed.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, vec!["src/new.rs"]);
    assert_eq!(f.branch_tip(&dev.branch), work);
    assert_eq!(head_of(&dev.path), work);
    assert!(dev.path.join("src/new.rs").is_file());
    assert_eq!(
        f.heads(Role::Developer).await,
        vec![(work.clone(), 1, actor().as_history_string())]
    );

    let rework = f.agent_clone(&dev).await;
    assert_eq!(head_of(&rework), work, "the recorded head for rework");
    let second = commit_file(&rework, "src/more.rs", "// more\n");
    let bundle = f.agent_bundle(&rework, &work);
    let imported = f
        .worktrees
        .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
        .await
        .expect("import the rework");
    assert_eq!(imported.head_sha, second);
    assert_eq!(f.heads(Role::Developer).await.len(), 2);
}

#[tokio::test]
async fn import_rejects_non_descendant() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let first = f.agent_clone(&dev).await;
    let second = f.agent_clone(&dev).await;
    let accepted = commit_file(&first, "src/first.rs", "// first\n");
    let bundle = f.agent_bundle(&first, &f.base);
    f.worktrees
        .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
        .await
        .expect("import the first work");
    commit_file(&second, "src/second.rs", "// second\n");
    let stale = f.agent_bundle(&second, &f.base);

    let error = refused(
        f.worktrees
            .import_bundle(&actor(), &dev, &stale, &ScopeRules::default_acceptance())
            .await,
    );

    assert!(matches!(error, WorktreeError::NotDescendant), "{error:?}");
    assert_eq!(f.branch_tip(&dev.branch), accepted);
    assert_eq!(head_of(&dev.path), accepted);
    assert_eq!(f.heads(Role::Developer).await.len(), 1);
}

#[tokio::test]
async fn import_enforces_scope() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let qa = f.create(Role::Qa).await;

    for (wt, path, violation) in [
        (
            &dev,
            "tests/acceptance/existing.rs",
            ScopeViolation::DeveloperTouchedQaPath("tests/acceptance/existing.rs".to_owned()),
        ),
        (
            &qa,
            "src/lib.rs",
            ScopeViolation::QaTouchedOutsideScope("src/lib.rs".to_owned()),
        ),
    ] {
        let clone = f.agent_clone(wt).await;
        commit_file(&clone, path, "// out of scope\n");
        let bundle = f.agent_bundle(&clone, &f.base);

        let error = refused(
            f.worktrees
                .import_bundle(&actor(), wt, &bundle, &ScopeRules::default_acceptance())
                .await,
        );

        assert!(
            matches!(&error, WorktreeError::Scope(violations) if *violations == vec![violation]),
            "{error:?}"
        );
        assert_eq!(f.branch_tip(&wt.branch), f.base);
        assert_eq!(head_of(&wt.path), f.base);
        assert_eq!(git(&wt.path, &["status", "--porcelain"]), "");
        assert!(f.heads(wt.role).await.is_empty());
    }
}

#[tokio::test]
async fn import_rejects_oversize_and_corrupt_bundle() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let mut settings = WorktreeSettings {
        repo_cache: f.settings.repo_cache.clone(),
        worktree_root: f.settings.worktree_root.clone(),
        bundle_max_bytes: 1_048_576,
    };
    let limited = RoleWorktrees::new(ledger(&f.db), Arc::new(GitWorktrees::new(&settings)));
    let big = f.scratch.path().join("big.bundle");
    std::fs::File::create(&big)
        .and_then(|file| file.set_len(1_048_577))
        .expect("write an oversize file");

    let error = refused(
        limited
            .import_bundle(&actor(), &dev, &big, &ScopeRules::default_acceptance())
            .await,
    );
    assert!(
        matches!(
            error,
            WorktreeError::Git(WorktreeGitError::BundleTooLarge(_))
        ),
        "{error:?}"
    );

    let corrupt = f.scratch.path().join("corrupt.bundle");
    std::fs::write(&corrupt, "this is not a bundle\n").expect("write a corrupt file");
    let error = refused(
        limited
            .import_bundle(&actor(), &dev, &corrupt, &ScopeRules::default_acceptance())
            .await,
    );
    assert!(
        matches!(error, WorktreeError::Git(WorktreeGitError::BadBundle(_))),
        "{error:?}"
    );

    settings.bundle_max_bytes = 16;
    let tiny = RoleWorktrees::new(ledger(&f.db), Arc::new(GitWorktrees::new(&settings)));
    let out = f.scratch.path().join("out.bundle");
    let error = refused(tiny.create_bundle(&dev, &out).await);
    assert!(
        matches!(
            error,
            WorktreeError::Git(WorktreeGitError::BundleTooLarge(_))
        ),
        "{error:?}"
    );
    assert!(!out.exists(), "an output above the limit is deleted");

    assert_eq!(f.branch_tip(&dev.branch), f.base);
    assert!(f.heads(Role::Developer).await.is_empty());
}

#[tokio::test]
async fn cleanup_removes_worktrees() {
    let f = Fixture::new().await;
    f.create(Role::Developer).await;
    f.create(Role::Qa).await;

    assert_eq!(f.worktrees.reap_run(f.run).await.expect("reap"), 2);
    assert_eq!(f.worktrees.reap_run(f.run).await.expect("reap again"), 0);
    assert!(listing(&f.settings.worktree_root).is_empty());

    let dev = f.create(Role::Developer).await;
    f.create(Role::Qa).await;
    f.worktrees.remove(&dev).await.expect("remove developer");
    assert!(!dev.path.exists());
    assert_eq!(f.registered().len(), 2, "the mirror and the QA worktree");
    assert_eq!(f.worktrees.reap_run(f.run).await.expect("reap"), 1);

    assert_eq!(f.registered().len(), 1, "only the mirror");
    for role in [Role::Developer, Role::Qa] {
        assert_eq!(f.branch_tip(&f.branch(role)), f.base, "evidence stays");
    }
}

#[tokio::test]
async fn path_escape_rejected() {
    let f = Fixture::new().await;
    let trees = f.trees();

    assert!(matches!(
        trees.path("..").await,
        Err(WorktreeGitError::PathEscape(_))
    ));
    assert!(matches!(
        trees
            .add(&f.slug, "../outside", "olympus/x", Some(&f.base))
            .await,
        Err(WorktreeGitError::PathEscape(_))
    ));

    let target = f.scratch.path().join("target");
    write(&target, "keep.txt", "keep\n");
    let before = listing(&target);
    std::os::unix::fs::symlink(&target, f.dir(Role::Developer)).expect("plant a symlink");
    let dir = format!("{}-developer", f.run);
    assert!(matches!(
        trees.inspect(&f.slug, &dir).await,
        Ok(DirState::Foreign)
    ));
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Developer, &f.base))
            .await,
    );
    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    f.worktrees.reap_run(f.run).await.expect("reap");
    assert_eq!(listing(&target), before, "the symlink target is untouched");

    f.set_task_key("///").await;
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Qa, &f.base))
            .await,
    );
    assert!(matches!(error, WorktreeError::InvalidTaskKey), "{error:?}");
    assert!(f.rows().await.is_empty());

    f.set_task_key("../../x").await;
    let qa = f.create(Role::Qa).await;
    assert!(
        canonical(&qa.path).starts_with(canonical(&f.settings.worktree_root)),
        "{}",
        qa.path.display()
    );
    assert!(qa.branch.starts_with("olympus/------x-"), "{}", qa.branch);
}

#[tokio::test]
async fn create_rejects_role_without_worktree() {
    let f = Fixture::new().await;

    for role in [Role::Explorer, Role::Analyst, Role::Oracle] {
        let error = refused(f.worktrees.create(&actor(), &f.spec(role, &f.base)).await);
        assert!(
            matches!(&error, WorktreeError::RoleWithoutWorktree(got) if *got == role),
            "{error:?}"
        );
    }
    let mut unknown = f.spec(Role::Developer, &f.base);
    unknown.run_id = RunId::from_uuid(new_id());
    let error = refused(f.worktrees.create(&actor(), &unknown).await);
    assert!(matches!(error, WorktreeError::RunNotFound), "{error:?}");

    assert!(listing(&f.settings.worktree_root).is_empty());
    assert!(f.rows().await.is_empty());
}

#[tokio::test]
async fn record_head_without_commits() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;

    let error = refused(f.record(&dev).await);

    assert!(matches!(error, WorktreeError::NoCommits), "{error:?}");
    assert!(f.heads(Role::Developer).await.is_empty());
}

#[tokio::test]
async fn change_limit() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    for i in 0..5001 {
        write(&dev.path, &format!("generated/{i}.txt"), "x\n");
    }
    commit_all(&dev.path);

    let error = refused(f.record(&dev).await);
    assert!(
        matches!(error, WorktreeError::TooManyChanges(5001)),
        "{error:?}"
    );
    assert!(f.heads(Role::Developer).await.is_empty());

    std::fs::remove_file(dev.path.join("generated/0.txt")).expect("drop one file");
    let head = commit_all(&dev.path);
    assert_eq!(f.record(&dev).await.expect("record 5000 changes"), 5000);
    assert_eq!(
        f.heads(Role::Developer).await,
        vec![(head, 5000, actor().as_history_string())]
    );
}

/// The real ledger, except that no role branch can be inserted.
struct FailingInsert {
    inner: Arc<PgRoleBranches>,
}

#[async_trait]
impl RoleBranches for FailingInsert {
    async fn project_slug(&self, project: ProjectId) -> Result<Option<String>, BranchLedgerError> {
        self.inner.project_slug(project).await
    }

    async fn branch_run(
        &self,
        project: ProjectId,
        branch: &str,
    ) -> Result<Option<RunId>, BranchLedgerError> {
        self.inner.branch_run(project, branch).await
    }

    async fn run_facts(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunWorkspaceFacts>, BranchLedgerError> {
        self.inner.run_facts(project, run).await
    }

    async fn find(
        &self,
        project: ProjectId,
        run: RunId,
        role: Role,
    ) -> Result<Option<RoleBranchRow>, BranchLedgerError> {
        self.inner.find(project, run, role).await
    }

    async fn for_run(&self, run: RunId) -> Result<Vec<(String, RoleBranchRow)>, BranchLedgerError> {
        self.inner.for_run(run).await
    }

    async fn insert(
        &self,
        _actor: &Actor,
        _new: NewRoleBranch,
    ) -> Result<RoleBranchRow, BranchLedgerError> {
        let error: AdapterError = "injected insert failure".into();
        Err(BranchLedgerError::Adapter(error))
    }

    async fn record_conflict(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        role: Role,
        pinned: &str,
        requested: &str,
    ) -> Result<(), BranchLedgerError> {
        self.inner
            .record_conflict(actor, project, run, role, pinned, requested)
            .await
    }

    async fn record_head(
        &self,
        actor: &Actor,
        branch: &RoleBranchRow,
        head_sha: &str,
        files_changed: i32,
    ) -> Result<bool, BranchLedgerError> {
        self.inner
            .record_head(actor, branch, head_sha, files_changed)
            .await
    }
}

#[tokio::test]
async fn failed_insert_removes_worktree() {
    let f = Fixture::new().await;
    let failing = RoleWorktrees::new(
        Arc::new(FailingInsert {
            inner: ledger(&f.db),
        }),
        Arc::new(f.trees()),
    );

    let error = refused(
        failing
            .create(&actor(), &f.spec(Role::Developer, &f.base))
            .await,
    );

    assert!(matches!(error, WorktreeError::Ledger(_)), "{error:?}");
    assert!(!f.dir(Role::Developer).exists());
    assert_eq!(f.registered().len(), 1, "no worktree is registered");
    assert!(f.rows().await.is_empty());
    let dev = f.create(Role::Developer).await;
    assert_eq!(head_of(&dev.path), f.base);
    assert_eq!(f.rows().await.len(), 1);
}

#[test]
fn settings_rules() {
    const CACHE: &str = "OLYMPUS_REPO_CACHE";
    const ROOT: &str = "OLYMPUS_WORKTREE_ROOT";
    const LIMIT: &str = "OLYMPUS_BUNDLE_MAX_BYTES";

    fn load(
        cache: Option<&str>,
        root: Option<&str>,
        limit: Option<&str>,
    ) -> Result<WorktreeSettings, SettingsError> {
        WorktreeSettings::from_lookup(&|name| {
            match name {
                CACHE => cache,
                ROOT => root,
                LIMIT => limit,
                _ => None,
            }
            .map(str::to_owned)
        })
    }

    assert!(matches!(
        load(None, Some("/srv/trees"), None),
        Err(SettingsError::Missing(CACHE))
    ));
    assert!(matches!(
        load(Some("/srv/cache"), None, None),
        Err(SettingsError::Missing(ROOT))
    ));
    for bad in ["cache", "/srv/../cache"] {
        assert!(
            matches!(
                load(Some(bad), Some("/srv/trees"), None),
                Err(SettingsError::Invalid(CACHE))
            ),
            "cache {bad}"
        );
        assert!(
            matches!(
                load(Some("/srv/cache"), Some(bad), None),
                Err(SettingsError::Invalid(ROOT))
            ),
            "root {bad}"
        );
    }
    for (cache, root) in [
        ("/srv/data", "/srv/data/trees"),
        ("/srv/data/cache", "/srv/data"),
        ("/srv/data", "/srv/data"),
    ] {
        assert!(
            matches!(
                load(Some(cache), Some(root), None),
                Err(SettingsError::Invalid(CACHE | ROOT))
            ),
            "{cache} and {root}"
        );
    }
    assert!(
        load(Some("/srv/data"), Some("/srv/data-trees"), None).is_ok(),
        "directories are compared by path components"
    );
    for bad in ["1048575", "1073741825", "x"] {
        assert!(
            matches!(
                load(Some("/srv/cache"), Some("/srv/trees"), Some(bad)),
                Err(SettingsError::Invalid(LIMIT))
            ),
            "limit {bad}"
        );
    }
    for (value, expected) in [
        (Some("1048576"), 1_048_576),
        (Some("1073741824"), 1_073_741_824),
        (None, 209_715_200),
    ] {
        let settings = load(Some("/srv/cache"), Some("/srv/trees"), value)
            .unwrap_or_else(|_| panic!("limit {value:?} is valid"));
        assert_eq!(settings.bundle_max_bytes, expected);
        assert_eq!(settings.repo_cache, Path::new("/srv/cache"));
        assert_eq!(settings.worktree_root, Path::new("/srv/trees"));
    }
}

/// Commits a symlink at `path` that points at a file outside the QA paths.
fn commit_symlink(dir: &Path, path: &str) -> String {
    let link = dir.join(path);
    std::fs::create_dir_all(link.parent().expect("a file has a parent"))
        .expect("create a directory");
    std::os::unix::fs::symlink("../../src/lib.rs", link).expect("create a symlink");
    commit_all(dir)
}

/// Commits a submodule entry at `path` without a `.gitmodules` file.
fn commit_gitlink(dir: &Path, path: &str) -> String {
    let target = head_of(dir);
    git(
        dir,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{target},{path}"),
        ],
    );
    git(dir, &["commit", "--quiet", "--message", "gitlink"]);
    head_of(dir)
}

#[tokio::test]
async fn links_under_qa_paths_are_scope_violations() {
    let f = Fixture::new().await;
    let qa = f.create(Role::Qa).await;
    let rules = ScopeRules::default_acceptance();

    for kind in ["symlink", "gitlink"] {
        let clone = f.agent_clone(&qa).await;
        let path = "tests/acceptance/link.rs";
        if kind == "symlink" {
            commit_symlink(&clone, path);
        } else {
            commit_gitlink(&clone, path);
        }
        let bundle = f.agent_bundle(&clone, &f.base);

        let error = refused(
            f.worktrees
                .import_bundle(&actor(), &qa, &bundle, &rules)
                .await,
        );

        assert!(
            matches!(&error, WorktreeError::Scope(violations) if !violations.is_empty()),
            "{kind}: {error:?}"
        );
        assert_eq!(f.branch_tip(&qa.branch), f.base, "{kind}");
        assert_eq!(head_of(&qa.path), f.base, "{kind}");
        assert!(f.heads(Role::Qa).await.is_empty(), "{kind}");
    }

    commit_symlink(&qa.path, "tests/acceptance/link.rs");
    let error = refused(f.record(&qa).await);
    assert!(
        matches!(&error, WorktreeError::Scope(violations) if !violations.is_empty()),
        "{error:?}"
    );
    assert!(f.heads(Role::Qa).await.is_empty());

    let dev = f.create(Role::Developer).await;
    commit_symlink(&dev.path, "src/links/link.rs");
    assert_eq!(
        f.record(&dev).await.expect("a link outside the QA paths"),
        1
    );
}

impl Fixture {
    fn limited(&self, max_tree_entries: usize, max_inflated_bytes: u64) -> RoleWorktrees {
        RoleWorktrees::new(ledger(&self.db), Arc::new(self.trees())).with_head_limits(HeadLimits {
            max_tree_entries,
            max_inflated_bytes,
        })
    }
}

#[test]
fn head_limits_default_to_the_card_values() {
    let limits = HeadLimits::default();

    assert_eq!(limits.max_tree_entries, 100_000);
    assert_eq!(limits.max_inflated_bytes, 512 * 1024 * 1024);
}

#[tokio::test]
async fn tree_above_the_entry_limit_is_refused() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let limited = f.limited(20, 1 << 20);
    let rules = ScopeRules::default_acceptance();
    let clone = f.agent_clone(&dev).await;
    for i in 0..40 {
        write(&clone, &format!("many/{i}.txt"), "x\n");
    }
    commit_all(&clone);
    let bundle = f.agent_bundle(&clone, &f.base);

    let error = refused(limited.import_bundle(&actor(), &dev, &bundle, &rules).await);
    assert!(
        matches!(error, WorktreeError::TooManyTreeEntries(..)),
        "{error:?}"
    );
    assert_eq!(f.branch_tip(&dev.branch), f.base);
    assert_eq!(head_of(&dev.path), f.base);

    for i in 0..40 {
        write(&dev.path, &format!("many/{i}.txt"), "x\n");
    }
    commit_all(&dev.path);
    let error = refused(limited.record_head(&actor(), &dev, &rules).await);
    assert!(
        matches!(error, WorktreeError::TooManyTreeEntries(..)),
        "{error:?}"
    );
    assert!(f.heads(Role::Developer).await.is_empty());

    git(&dev.path, &["reset", "--quiet", "--hard", &f.base]);
    commit_file(&dev.path, "src/new.rs", "// work\n");
    limited
        .record_head(&actor(), &dev, &rules)
        .await
        .expect("a tree below the limit");
}

#[tokio::test]
async fn inflated_blobs_above_the_limit_are_refused() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    // The unchanged files of the base are together larger than this limit.
    let limited = f.limited(1000, 64);
    let rules = ScopeRules::default_acceptance();
    let clone = f.agent_clone(&dev).await;
    write(&clone, "src/a.txt", &"a".repeat(40));
    write(&clone, "src/b.txt", &"b".repeat(40));
    commit_all(&clone);
    let bundle = f.agent_bundle(&clone, &f.base);

    let error = refused(limited.import_bundle(&actor(), &dev, &bundle, &rules).await);
    assert!(
        matches!(error, WorktreeError::InflatedTooLarge(..)),
        "added blobs are summed: {error:?}"
    );
    assert_eq!(f.branch_tip(&dev.branch), f.base);
    assert_eq!(head_of(&dev.path), f.base);

    commit_file(&dev.path, "src/lib.rs", &"z".repeat(100_000));
    let error = refused(limited.record_head(&actor(), &dev, &rules).await);
    assert!(
        matches!(error, WorktreeError::InflatedTooLarge(..)),
        "changed blobs count: {error:?}"
    );
    assert!(f.heads(Role::Developer).await.is_empty());

    git(&dev.path, &["reset", "--quiet", "--hard", &f.base]);
    commit_file(&dev.path, "src/new.rs", "// work\n");
    limited
        .record_head(&actor(), &dev, &rules)
        .await
        .expect("unchanged blobs do not count");
}

/// Fails the test instead of hanging it when a call ignores its time limit.
async fn bounded<T>(call: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), call)
        .await
        .expect("the call ends by its own time limit")
}

#[tokio::test]
async fn git_commands_on_a_worktree_time_out() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    // Every call below starts by reading the mirror, and no `git` command on it can finish.
    block_readers(&f.mirror_dir().join("config"));
    let trees = f.trees().with_timeout(Duration::from_millis(200));
    let dir = format!("{}-developer", f.run);

    assert!(matches!(
        bounded(trees.inspect(&f.slug, &dir)).await,
        Err(WorktreeGitError::Timeout)
    ));
    assert!(matches!(
        bounded(trees.changes(&f.slug, &f.base, &f.base)).await,
        Err(WorktreeGitError::Timeout)
    ));
    let out = f.scratch.path().join("timeout.bundle");
    assert!(matches!(
        bounded(trees.create_bundle(&f.slug, &dir, &dev.branch, &out)).await,
        Err(WorktreeGitError::Timeout)
    ));
    let slow = RoleWorktrees::new(ledger(&f.db), Arc::new(trees));
    let error = refused(bounded(slow.create(&actor(), &f.spec(Role::Qa, &f.base))).await);
    assert!(
        matches!(error, WorktreeError::Git(WorktreeGitError::Timeout)),
        "{error:?}"
    );
}

/// Leaves the lock that a killed `git worktree add` leaves on its registration.
fn lock_registration(f: &Fixture, role: Role) -> PathBuf {
    let admin = f
        .mirror_dir()
        .join("worktrees")
        .join(format!("{}-{}", f.run, role.as_str()));
    std::fs::write(admin.join("locked"), "initializing\n").expect("lock the registration");
    admin
}

#[tokio::test]
async fn remove_clears_a_locked_registration() {
    let f = Fixture::new().await;

    for (role, directory_left) in [(Role::Developer, false), (Role::Qa, true)] {
        let branch = f.branch(role);
        let dir = format!("{}-{}", f.run, role.as_str());
        f.trees()
            .add(&f.slug, &dir, &branch, Some(&f.base))
            .await
            .expect("add the worktree without a row");
        let admin = lock_registration(&f, role);
        if !directory_left {
            std::fs::remove_dir_all(f.dir(role)).expect("lose the directory");
        }
        let killed = RoleWorktree {
            project_id: f.project,
            run_id: f.run,
            path: f.dir(role),
            branch: branch.clone(),
            role,
            base_sha: f.base.clone(),
        };

        f.worktrees.remove(&killed).await.expect("remove");

        assert!(!admin.exists(), "{role:?}: the registration is gone");
        assert!(!f.dir(role).exists());
        let again = f.create(role).await;
        assert_eq!(head_of(&again.path), f.base);
    }

    lock_registration(&f, Role::Developer);
    assert_eq!(f.worktrees.reap_run(f.run).await.expect("reap"), 2);
    assert_eq!(f.registered().len(), 1, "only the mirror");
    f.create(Role::Developer).await;
}

#[tokio::test]
async fn existing_worktree_at_base_is_adopted() {
    let f = Fixture::new().await;
    let branch = f.branch(Role::Developer);
    let dir = format!("{}-developer", f.run);
    f.trees()
        .add(&f.slug, &dir, &branch, Some(&f.base))
        .await
        .expect("add the worktree and crash before the insert");

    let dev = f.create(Role::Developer).await;

    assert_eq!(dev.branch, branch);
    assert_eq!(canonical(&dev.path), canonical(&f.dir(Role::Developer)));
    assert_eq!(head_of(&dev.path), f.base);
    assert_eq!(f.rows().await.len(), 1);
    assert_eq!(f.audit_count("worktree.role_branch.created").await, 1);

    let qa_branch = f.branch(Role::Qa);
    let qa_dir = format!("{}-qa", f.run);
    f.trees()
        .add(&f.slug, &qa_dir, &qa_branch, Some(&f.base))
        .await
        .expect("add the QA worktree without a row");
    let moved = commit_file(&f.dir(Role::Qa), "tests/acceptance/new.rs", "// check\n");
    let error = refused(
        f.worktrees
            .create(&actor(), &f.spec(Role::Qa, &f.base))
            .await,
    );
    assert!(
        matches!(error, WorktreeError::Conflict(_)),
        "a worktree above the base is not adopted: {error:?}"
    );
    assert_eq!(f.branch_tip(&qa_branch), moved);
    assert_eq!(f.rows().await.len(), 1);
}

/// Runs `git` with `input` on its standard input and returns its trimmed output.
fn git_stdin(dir: &Path, args: &[&str], input: &str) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn git");
    child
        .stdin
        .take()
        .expect("standard input is piped")
        .write_all(input.as_bytes())
        .expect("write the input");
    let output = child.wait_with_output().expect("run git");
    assert!(output.status.success(), "git {args:?} failed");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[tokio::test]
async fn bundle_with_a_dot_git_tree_entry_is_bad() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let clone = f.agent_clone(&dev).await;
    let blob = git_stdin(&clone, &["hash-object", "-w", "--stdin"], "hostile\n");
    let entries = format!(
        "{}\n100644 blob {blob}\t.git\n",
        git(&clone, &["ls-tree", "HEAD"])
    );
    let tree = git_stdin(&clone, &["mktree"], &entries);
    let commit = git(&clone, &["commit-tree", &tree, "-p", &f.base, "-m", "bad"]);
    git(&clone, &["update-ref", "--no-deref", "HEAD", &commit]);
    let bundle = f.agent_bundle(&clone, &f.base);

    let error = refused(
        f.worktrees
            .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
            .await,
    );

    assert!(
        matches!(error, WorktreeError::Git(WorktreeGitError::BadBundle(_))),
        "{error:?}"
    );
    assert_eq!(f.branch_tip(&dev.branch), f.base);
    assert!(f.heads(Role::Developer).await.is_empty());
}

#[tokio::test]
async fn read_bundle_returns_the_head_of_its_own_bundle() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let mut bundles = Vec::new();
    for name in ["src/one.rs", "src/two.rs"] {
        let clone = f.agent_clone(&dev).await;
        let head = commit_file(&clone, name, "// work\n");
        bundles.push((f.agent_bundle(&clone, &f.base), head));
    }
    let trees = f.trees();
    let dir = format!("{}-developer", f.run);

    for round in 0..25 {
        let (first, second) = tokio::join!(
            trees.read_bundle(&f.slug, &dir, &bundles[0].0),
            trees.read_bundle(&f.slug, &dir, &bundles[1].0),
        );
        assert_eq!(
            first.expect("read the first"),
            bundles[0].1,
            "round {round}"
        );
        assert_eq!(
            second.expect("read the second"),
            bundles[1].1,
            "round {round}"
        );
    }
}

/// The real ledger, except that another writer records `competing` just before each head.
struct RacingLedger {
    inner: Arc<PgRoleBranches>,
    competing: String,
}

#[async_trait]
impl RoleBranches for RacingLedger {
    async fn project_slug(&self, project: ProjectId) -> Result<Option<String>, BranchLedgerError> {
        self.inner.project_slug(project).await
    }

    async fn branch_run(
        &self,
        project: ProjectId,
        branch: &str,
    ) -> Result<Option<RunId>, BranchLedgerError> {
        self.inner.branch_run(project, branch).await
    }

    async fn run_facts(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunWorkspaceFacts>, BranchLedgerError> {
        self.inner.run_facts(project, run).await
    }

    async fn find(
        &self,
        project: ProjectId,
        run: RunId,
        role: Role,
    ) -> Result<Option<RoleBranchRow>, BranchLedgerError> {
        self.inner.find(project, run, role).await
    }

    async fn for_run(&self, run: RunId) -> Result<Vec<(String, RoleBranchRow)>, BranchLedgerError> {
        self.inner.for_run(run).await
    }

    async fn insert(
        &self,
        actor: &Actor,
        new: NewRoleBranch,
    ) -> Result<RoleBranchRow, BranchLedgerError> {
        self.inner.insert(actor, new).await
    }

    async fn record_conflict(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        role: Role,
        pinned: &str,
        requested: &str,
    ) -> Result<(), BranchLedgerError> {
        self.inner
            .record_conflict(actor, project, run, role, pinned, requested)
            .await
    }

    async fn record_head(
        &self,
        actor: &Actor,
        branch: &RoleBranchRow,
        head_sha: &str,
        files_changed: i32,
    ) -> Result<bool, BranchLedgerError> {
        self.inner
            .record_head(actor, branch, &self.competing, 1)
            .await?;
        self.inner
            .record_head(actor, branch, head_sha, files_changed)
            .await
    }
}

#[tokio::test]
async fn stale_head_record_is_a_conflict() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let checked = commit_file(&dev.path, "src/new.rs", "// work\n");
    let newer = commit_file(&dev.path, "src/more.rs", "// more\n");
    git(&dev.path, &["reset", "--quiet", "--hard", &checked]);
    let racing = RoleWorktrees::new(
        Arc::new(RacingLedger {
            inner: ledger(&f.db),
            competing: newer.clone(),
        }),
        Arc::new(f.trees()),
    );

    let error = refused(
        racing
            .record_head(&actor(), &dev, &ScopeRules::default_acceptance())
            .await,
    );

    assert!(matches!(error, WorktreeError::Conflict(_)), "{error:?}");
    let heads: Vec<String> = f
        .heads(Role::Developer)
        .await
        .into_iter()
        .map(|head| head.0)
        .collect();
    assert_eq!(
        heads,
        vec![newer],
        "the recorded head never moves backwards"
    );
}

#[tokio::test]
async fn concurrent_head_records_have_one_winner() {
    let f = Fixture::new().await;
    f.create(Role::Developer).await;
    let ledger = ledger(&f.db);
    let actor = actor();

    for round in 0..10 {
        let row = ledger
            .find(f.project, f.run, Role::Developer)
            .await
            .expect("read the row")
            .expect("the row exists");
        let first = format!("{:040x}", 2 * round + 1);
        let second = format!("{:040x}", 2 * round + 2);

        let (a, b) = tokio::join!(
            ledger.record_head(&actor, &row, &first, 1),
            ledger.record_head(&actor, &row, &second, 1),
        );

        assert!(
            matches!((&a, &b), (Ok(true), Err(_)) | (Err(_), Ok(true))),
            "round {round}: one record wins, got {a:?} and {b:?}"
        );
        assert_eq!(f.heads(Role::Developer).await.len(), round + 1);
    }
}

// Refused bundles (T16): the objects of a bundle that is not accepted leave the mirror.

impl Fixture {
    /// The markers of packs that are not settled yet.
    fn markers(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.mirror_dir().join("objects/pack"))
            .expect("list the packs")
            .map(|entry| entry.expect("a directory entry").path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext == "olympus-incoming")
            })
            .collect()
    }

    fn holds_commit(&self, sha: &str) -> bool {
        Command::new("git")
            .current_dir(self.mirror_dir())
            .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
            .stderr(Stdio::null())
            .status()
            .expect("run git")
            .success()
    }

    /// An agent commit of `path` above the worktree head, with its bundle.
    async fn agent_work(&self, wt: &RoleWorktree, path: &str, content: &str) -> (String, PathBuf) {
        let clone = self.agent_clone(wt).await;
        let start = head_of(&clone);
        let head = commit_file(&clone, path, content);
        let bundle = self.agent_bundle(&clone, &start);
        assert!(!self.holds_commit(&head), "the mirror must not have it yet");
        (head, bundle)
    }
}

/// The name of the worktree directory, as the port takes it.
fn dir_name(wt: &RoleWorktree) -> String {
    wt.path
        .file_name()
        .expect("a directory name")
        .to_string_lossy()
        .into_owned()
}

#[tokio::test]
async fn refused_bundle_leaves_no_objects() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let (head, bundle) = f
        .agent_work(&dev, "tests/acceptance/existing.rs", "// weaker\n")
        .await;

    let error = refused(
        f.worktrees
            .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
            .await,
    );

    assert!(matches!(error, WorktreeError::Scope(_)), "{error:?}");
    assert!(
        !f.holds_commit(&head),
        "the objects of a refused bundle remain"
    );
    assert_eq!(f.markers(), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn accepted_bundle_keeps_objects() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let (head, bundle) = f.agent_work(&dev, "src/feature.rs", "// work\n").await;

    f.worktrees
        .import_bundle(&actor(), &dev, &bundle, &ScopeRules::default_acceptance())
        .await
        .expect("import the bundle");

    assert!(f.holds_commit(&head));
    assert_eq!(f.markers(), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn unsettled_bundle_is_removed_by_the_next_read() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let (first, first_bundle) = f.agent_work(&dev, "src/first.rs", "// one\n").await;
    let (second, second_bundle) = f.agent_work(&dev, "src/second.rs", "// two\n").await;
    let trees = f.trees();
    let dir = dir_name(&dev);

    // The process stops before the bundle is settled.
    trees
        .read_bundle(&f.slug, &dir, &first_bundle)
        .await
        .expect("read the first bundle");
    trees
        .read_bundle(&f.slug, &dir, &second_bundle)
        .await
        .expect("read the second bundle");

    assert!(!f.holds_commit(&first), "the unsettled objects remain");
    assert!(f.holds_commit(&second));
}

#[tokio::test]
async fn rereading_an_accepted_pack_never_marks_it() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let (head, bundle) = f.agent_work(&dev, "src/first.rs", "// one\n").await;
    let (_, other) = f.agent_work(&dev, "src/second.rs", "// two\n").await;
    let trees = f.trees();
    let dir = dir_name(&dev);

    trees
        .read_bundle(&f.slug, &dir, &bundle)
        .await
        .expect("read the bundle");
    assert_eq!(f.markers().len(), 1, "a new pack is marked until settled");
    trees
        .settle_bundle(&f.slug, &dir, true)
        .await
        .expect("accept the bundle");
    assert_eq!(f.markers(), Vec::<PathBuf>::new());

    trees
        .read_bundle(&f.slug, &dir, &bundle)
        .await
        .expect("read the bundle again");
    assert_eq!(f.markers(), Vec::<PathBuf>::new(), "an old pack was marked");
    trees
        .settle_bundle(&f.slug, &dir, false)
        .await
        .expect("refuse");
    trees
        .read_bundle(&f.slug, &dir, &other)
        .await
        .expect("read another bundle");
    assert!(f.holds_commit(&head), "an accepted pack was removed");
}

/// The pack files of the mirror, sorted.
fn pack_files(f: &Fixture) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(f.mirror_dir().join("objects/pack"))
        .map(|entries| {
            entries
                .map(|entry| entry.expect("a directory entry").path())
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

#[tokio::test]
async fn bundle_with_a_missing_head_leaves_no_pack() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let (head, bundle) = f.agent_work(&dev, "src/first.rs", "// one\n").await;
    // The header names a commit that the pack lacks.
    let mut bytes = std::fs::read(&bundle).expect("read the bundle");
    let line = format!("{head} HEAD\n");
    let at = bytes
        .windows(line.len())
        .position(|window| window == line.as_bytes())
        .expect("the HEAD line");
    bytes[at..at + 40].fill(b'1');
    std::fs::write(&bundle, bytes).expect("write the bundle");
    let before = pack_files(&f);

    let read = f
        .trees()
        .read_bundle(&f.slug, &dir_name(&dev), &bundle)
        .await;

    assert!(read.is_err(), "{read:?}");
    assert_eq!(pack_files(&f), before);
    assert!(!f.holds_commit(&head));
}

#[tokio::test]
async fn identical_packs_of_two_directories_do_not_remove_each_other() {
    let f = Fixture::new().await;
    let dev = f.create(Role::Developer).await;
    let qa = f.create(Role::Qa).await;
    let (head, bundle) = f.agent_work(&dev, "src/first.rs", "// one\n").await;
    let trees = f.trees();
    let (first, second) = (dir_name(&dev), dir_name(&qa));
    for dir in [&first, &second] {
        trees
            .read_bundle(&f.slug, dir, &bundle)
            .await
            .expect("read the bundle");
    }

    trees
        .settle_bundle(&f.slug, &first, false)
        .await
        .expect("refuse the first");
    assert!(f.holds_commit(&head), "the pack of the other was removed");

    trees
        .settle_bundle(&f.slug, &second, false)
        .await
        .expect("refuse the second");
    assert!(!f.holds_commit(&head), "a refused pack remains");
    assert_eq!(f.markers(), Vec::<PathBuf>::new());
}
