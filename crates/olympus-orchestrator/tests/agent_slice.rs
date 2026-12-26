//! AC-10 (agent-delivery T10): a run of the agent delivery goes on without a browser, keeps its
//! role branches, pinned evidence pair and artifacts over a restart of the orchestrator, is
//! reworked once, and reaches the approval step without a production mutation.
//!
//! The real worker, delivery steps and PostgreSQL (`OLYMPUS_TEST_DATABASE_URL`), with a fake
//! cluster, a fixture check runner and `FakeGithub`. Every wait is for a state, with a deadline.

// reason: test code may spawn processes and tasks and read the environment
#![allow(clippy::disallowed_methods)]

#[allow(dead_code)]
#[path = "agent_slice/mod.rs"]
mod harness;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use harness::{
    Dirs, PROJECT_SLUG, REPOSITORY, SliceError, WorldInfo, orchestrator::run_orchestrator,
    report::report, world::World,
};
use olympus_app::{artifacts::verify, verification::ports::VerificationLedger};
use olympus_domain::{
    domain::actor::Actor,
    evidence::{
        InvalidationReason, StatusFacts, VerdictOutcome, VerdictRow, VerdictStatus, verdict_status,
    },
    ids::{ArtifactId, ProjectId, RunId, TaskId},
    workflow::{
        role_branch::{branch_name, integration_branch_name},
        roles::Role,
    },
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::{
    PgArtifactCatalog,
    evidence::PgVerificationLedger,
    workflow::{
        seed::create_project_with_default_workflow,
        start_run::{RequestKey, StartRunCommand, start_run},
    },
};
use olympus_testkit::{PvcStore, TestDb, fixtures};
use serde_json::{Value, json};
use sqlx::Row;
use tokio::{sync::oneshot, task::JoinHandle};
use uuid::Uuid;

const TASK_KEY: &str = "T-1";
const DEADLINE: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(200);

/// `work`, or a failure that says what did not end.
async fn within<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(DEADLINE, work)
        .await
        .unwrap_or_else(|_| panic!("{what} did not end within {DEADLINE:?}"))
}

/// `git` in `dir` without the configuration of the machine. Returns the exit status and stdout.
fn git_output(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .expect("run git");
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success(), stdout)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let (ok, stdout) = git_output(dir, args);
    assert!(ok, "git {args:?} failed in {}", dir.display());
    stdout
}

/// One running orchestrator. A restart stops it and starts another one.
struct Orchestrator {
    stop: oneshot::Sender<()>,
    handle: JoinHandle<Result<(), SliceError>>,
}

impl Orchestrator {
    fn start(url: &str, dirs: &Dirs, info: &WorldInfo, key: &str) -> Self {
        let (url, dirs, info, key) = (url.to_owned(), dirs.clone(), info.clone(), key.to_owned());
        let (stop, stopped) = oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            run_orchestrator(&url, &dirs, &info, &key, async {
                // A dropped sender stops the orchestrator too.
                let _ = stopped.await;
            })
            .await
        });
        Self { stop, handle }
    }

    async fn stop(self) {
        assert!(!self.handle.is_finished(), "the orchestrator ended alone");
        self.stop.send(()).expect("the orchestrator listens");
        within("the stop of the orchestrator", self.handle)
            .await
            .expect("the orchestrator did not panic")
            .expect("the orchestrator stopped cleanly");
    }
}

/// Polls until `sql`, which counts rows of the run, is above zero.
async fn wait_for(what: &str, db: &TestDb, run: RunId, sql: &str, orchestrator: &Orchestrator) {
    let started = Instant::now();
    loop {
        let count: i64 = sqlx::query_scalar(sql)
            .bind(run.as_uuid())
            .fetch_one(&db.admin)
            .await
            .expect("poll the run");
        if count > 0 {
            return;
        }
        let state: String = sqlx::query_scalar(
            "SELECT r.status::text || ' ' || COALESCE(r.status_reason, '') || '; ' || \
             COALESCE((SELECT string_agg(s.node_key || '#' || s.iteration || '=' || s.status::text, \
             ', ' ORDER BY s.created_at) FROM olympus.step s WHERE s.run_id = r.id), '') \
             FROM olympus.run r WHERE r.id = $1",
        )
        .bind(run.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("read the run state");
        assert!(
            !orchestrator.handle.is_finished(),
            "the orchestrator ended while waiting for {what}: {state}"
        );
        assert!(
            state.starts_with("running "),
            "the run stopped before {what}: {state}"
        );
        assert!(
            started.elapsed() < DEADLINE,
            "{what} was not reached within {DEADLINE:?}: {state}"
        );
        tokio::time::sleep(POLL).await;
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Branch {
    branch: String,
    base_sha: String,
    /// Oldest first.
    heads: Vec<String>,
}

impl Branch {
    fn head(&self) -> &str {
        self.heads.last().expect("a recorded head")
    }
}

/// What the database holds of the run at one moment.
#[derive(Debug, Clone)]
struct Snapshot {
    run: RunId,
    task: TaskId,
    /// `(node key, iteration)` to step id.
    steps: BTreeMap<(String, i32), Uuid>,
    /// By role.
    branches: BTreeMap<String, Branch>,
    /// Newest first.
    verdicts: Vec<VerdictRow>,
    /// Id to name.
    artifacts: BTreeMap<Uuid, String>,
    /// Attempt ids of the agent Jobs, by role.
    attempts: BTreeMap<String, BTreeSet<Uuid>>,
}

async fn verdicts(db: &TestDb, project: ProjectId, run: RunId) -> Vec<VerdictRow> {
    PgVerificationLedger::new(db.app.clone(), Arc::new(SystemClock))
        .by_run(project, run)
        .await
        .expect("read the verdicts")
}

async fn capture(db: &TestDb, project: ProjectId, run: RunId) -> Snapshot {
    let task: Uuid = sqlx::query_scalar("SELECT task_id FROM olympus.run WHERE id = $1")
        .bind(run.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("read the run");
    let steps = sqlx::query("SELECT node_key, iteration, id FROM olympus.step WHERE run_id = $1")
        .bind(run.as_uuid())
        .fetch_all(&db.admin)
        .await
        .expect("read the steps")
        .iter()
        .map(|row| ((row.get("node_key"), row.get("iteration")), row.get("id")))
        .collect();
    let mut branches = BTreeMap::new();
    for row in sqlx::query(
        "SELECT b.role, b.branch, b.base_sha, \
         ARRAY(SELECT h.head_sha FROM olympus.role_branch_head h \
               WHERE h.role_branch_id = b.id ORDER BY h.seq) AS heads \
         FROM olympus.role_branch b WHERE b.run_id = $1",
    )
    .bind(run.as_uuid())
    .fetch_all(&db.admin)
    .await
    .expect("read the branches")
    {
        branches.insert(
            row.get("role"),
            Branch {
                branch: row.get("branch"),
                base_sha: row.get("base_sha"),
                heads: row.get("heads"),
            },
        );
    }
    let artifacts = sqlx::query("SELECT id, name FROM olympus.artifact WHERE run_id = $1")
        .bind(run.as_uuid())
        .fetch_all(&db.admin)
        .await
        .expect("read the artifacts")
        .iter()
        .map(|row| (row.get("id"), row.get("name")))
        .collect();
    let mut attempts: BTreeMap<String, BTreeSet<Uuid>> = BTreeMap::new();
    for (attempt, role, ..) in jobs(db, run).await {
        attempts.entry(role).or_default().insert(attempt);
    }
    Snapshot {
        attempts,
        run,
        task: TaskId(task),
        steps,
        branches,
        verdicts: verdicts(db, project, run).await,
        artifacts,
    }
}

/// `(attempt id, role, node key, iteration, outcome)` of every agent Job of the run.
async fn jobs(db: &TestDb, run: RunId) -> Vec<(Uuid, String, String, i32, Option<String>)> {
    sqlx::query_as(
        "SELECT j.attempt_id, j.role, s.node_key, s.iteration, j.outcome \
         FROM olympus.agent_job j JOIN olympus.step s ON s.id = j.step_id \
         WHERE j.run_id = $1 ORDER BY j.created_at, j.attempt_id",
    )
    .bind(run.as_uuid())
    .fetch_all(&db.admin)
    .await
    .expect("read the Jobs")
}

fn steps_of(snapshot: &Snapshot, node: &str) -> Vec<i32> {
    snapshot
        .steps
        .keys()
        .filter(|(key, _)| key == node)
        .map(|(_, iteration)| *iteration)
        .collect()
}

async fn step_statuses(db: &TestDb, run: RunId, node: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT status::text FROM olympus.step WHERE run_id = $1 AND node_key = $2 \
         ORDER BY iteration",
    )
    .bind(run.as_uuid())
    .bind(node)
    .fetch_all(&db.admin)
    .await
    .expect("read the step statuses")
}

fn assert_role_branches(snapshot: &Snapshot, dirs: &Dirs, info: &WorldInfo) {
    let mirror: PathBuf = dirs.work.join("cache").join(format!("{PROJECT_SLUG}.git"));
    assert_eq!(
        snapshot.branches.keys().collect::<Vec<_>>(),
        ["developer", "qa"],
        "two role-owned branches"
    );
    for (role, kind) in [("developer", Role::Developer), ("qa", Role::Qa)] {
        let branch = &snapshot.branches[role];
        assert_eq!(
            Some(&branch.branch),
            branch_name(TASK_KEY, snapshot.run, kind).as_ref()
        );
        assert_eq!(branch.base_sha, info.source_revision, "{role} base");
        assert_eq!(
            git(
                &mirror,
                &["rev-parse", &format!("refs/heads/{}", branch.branch)]
            ),
            branch.head(),
            "the {role} ref of the mirror is at the newest head"
        );
    }
    let developer = &snapshot.branches["developer"];
    assert_eq!(
        developer.heads.len(),
        2,
        "the rework added a developer head"
    );
    assert!(
        git_output(
            &mirror,
            &[
                "merge-base",
                "--is-ancestor",
                &developer.heads[0],
                developer.head()
            ]
        )
        .0,
        "the reworked head descends from the first head"
    );
    let changed = |branch: &Branch| -> BTreeSet<String> {
        git(
            &mirror,
            &["diff", "--name-only", &branch.base_sha, branch.head()],
        )
        .lines()
        .map(str::to_owned)
        .collect()
    };
    let developer_paths = changed(developer);
    assert!(
        developer_paths.contains("src/greeter-fix.txt"),
        "{developer_paths:?}"
    );
    assert!(
        developer_paths.iter().all(|path| path.starts_with("src/")),
        "{developer_paths:?}"
    );
    assert_eq!(
        changed(&snapshot.branches["qa"]),
        BTreeSet::from(["tests/acceptance/greeter.txt".to_owned()])
    );
}

async fn assert_pinned_pair(db: &TestDb, snapshot: &Snapshot, dirs: &Dirs) {
    let [newest, older] = snapshot.verdicts.as_slice() else {
        panic!("two verdicts, not {:?}", snapshot.verdicts);
    };
    let (brief, brief_revision, pack): (Uuid, i32, Uuid) = sqlx::query_as(
        "SELECT id, revision, context_pack_id FROM olympus.analyst_brief WHERE run_id = $1 \
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(snapshot.run.as_uuid())
    .fetch_one(&db.admin)
    .await
    .expect("read the brief");
    let developer = &snapshot.branches["developer"];
    let qa = &snapshot.branches["qa"];
    assert_eq!(newest.outcome, VerdictOutcome::Pass);
    assert_eq!(newest.developer_sha, developer.head());
    assert_eq!(newest.qa_sha, qa.head());
    assert_eq!(older.developer_sha, developer.heads[0]);
    assert_eq!(older.qa_sha, qa.head());

    let facts = StatusFacts {
        brief_id: brief,
        brief_revision,
        developer_head: developer.head().to_owned(),
        qa_head: qa.head().to_owned(),
        git: None,
    };
    assert_eq!(verdict_status(newest, &facts), VerdictStatus::Current);
    assert_eq!(
        verdict_status(older, &facts),
        VerdictStatus::Invalidated(vec![InvalidationReason::DeveloperShaChanged {
            current: developer.head().to_owned()
        }])
    );
    let mirror = dirs.work.join("cache").join(format!("{PROJECT_SLUG}.git"));
    for verdict in [newest, older] {
        assert_eq!(
            git(
                &mirror,
                &[
                    "rev-parse",
                    &format!("{}^{{tree}}", verdict.composed_commit_sha)
                ]
            ),
            verdict.composed_tree_sha,
            "the mirror keeps the verified tree"
        );
    }

    let pins: Vec<(String, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT j.role, p.brief_id, p.context_pack_id FROM olympus.agent_job j \
         LEFT JOIN olympus.attempt_input_pin p ON p.attempt_id = j.attempt_id \
         WHERE j.run_id = $1 AND j.role IN ('developer', 'qa', 'oracle') ORDER BY j.role",
    )
    .bind(snapshot.run.as_uuid())
    .fetch_all(&db.admin)
    .await
    .expect("read the pins");
    let roles: Vec<&str> = pins.iter().map(|(role, ..)| role.as_str()).collect();
    assert_eq!(roles, ["developer", "developer", "oracle", "oracle", "qa"]);
    for (role, pinned_brief, pinned_pack) in &pins {
        assert_eq!(
            (*pinned_brief, *pinned_pack),
            (Some(brief), Some(pack)),
            "the pin of a {role} Job"
        );
    }
}

async fn assert_artifacts(db: &TestDb, project: ProjectId, snapshot: &Snapshot, dirs: &Dirs) {
    let names: Vec<&str> = snapshot.artifacts.values().map(String::as_str).collect();
    for name in ["context-pack-r1.json", "analyst-brief-r1.json"] {
        assert!(names.contains(&name), "{name} is missing from {names:?}");
    }
    let evidence: BTreeSet<Uuid> = snapshot
        .artifacts
        .iter()
        .filter(|(_, name)| name.starts_with("verification-") && name.ends_with(".json"))
        .map(|(id, _)| *id)
        .collect();
    let of_verdicts: BTreeSet<Uuid> = snapshot
        .verdicts
        .iter()
        .map(|verdict| verdict.evidence_artifact_id.as_uuid())
        .collect();
    assert_eq!(of_verdicts.len(), snapshot.verdicts.len());
    assert_eq!(evidence, of_verdicts, "one evidence artifact per verdict");
    let jobs = jobs(db, snapshot.run).await;
    assert!(!jobs.is_empty());
    for (attempt, role, ..) in jobs {
        let name = format!("transcript-{attempt}.jsonl");
        assert!(
            names.contains(&name.as_str()),
            "the {role} Job has no {name} in {names:?}"
        );
    }
    let catalog = PgArtifactCatalog::new(db.app.clone());
    let store = PvcStore::open(dirs.artifacts.clone())
        .await
        .expect("open the artifact store");
    for (id, name) in &snapshot.artifacts {
        verify(&catalog, &store, project, ArtifactId(*id))
            .await
            .unwrap_or_else(|error| panic!("artifact {name} does not verify: {error}"));
    }
}

/// The restart ran no agent Job again, for any role.
fn assert_same_attempts(before: &Snapshot, after: &Snapshot) {
    assert_eq!(
        before.attempts.keys().collect::<Vec<_>>(),
        ["analyst", "developer", "explorer", "oracle", "qa"],
        "every role had a Job before the restart"
    );
    assert_eq!(after.attempts, before.attempts, "attempt ids by role");
}

/// The file that the report counts GitHub mutations from holds what the run asked for, so a
/// count of zero there is not the count of an empty file.
fn assert_github_file(dirs: &Dirs, run: RunId, world: &World) {
    let text = std::fs::read_to_string(dirs.work.join("github.json")).expect("read github.json");
    let file: Value = serde_json::from_str(&text).expect("github.json is JSON");
    let dispatched = world.github().dispatches();
    let [dispatch, build] = list(&file, "dispatches") else {
        panic!("two dispatches in github.json, not {}", file["dispatches"]);
    };
    assert_eq!(build["workflow"], json!("candidate-build.yml"));
    assert_eq!(build["git_ref"], json!("main"));
    assert_eq!(dispatch["workflow"], json!("candidate-build.yml"));
    assert_eq!(dispatch["run_id"], json!(dispatched[0].run_id));
    assert_eq!(dispatch["head_sha"], json!(dispatched[0].head_sha));
    let [pull] = list(&file, "pull_requests") else {
        panic!(
            "one pull request in github.json, not {}",
            file["pull_requests"]
        );
    };
    let integration = integration_branch_name(TASK_KEY, run).expect("a branch name");
    assert_eq!(pull["head"]["ref"], json!(integration));
}

/// `main` of the fake repository holds the verified tree, as the recorded merge of the run,
/// and the pair of that commit is recorded once.
async fn assert_verified_merge(db: &TestDb, snapshot: &Snapshot, world: &World) {
    let (merged, tree): (String, String) = sqlx::query_as(
        "SELECT merged_sha, merged_tree_sha FROM olympus.candidate_merge WHERE run_id = $1",
    )
    .bind(snapshot.run.as_uuid())
    .fetch_one(&db.admin)
    .await
    .expect("the recorded merge");
    let main = world.github().branch_tip(REPOSITORY, "main");
    assert_eq!(main.as_deref(), Some(merged.as_str()));
    assert_eq!(tree, snapshot.verdicts[0].composed_tree_sha);
    assert_eq!(
        git(
            &world.github().repo_dir(REPOSITORY),
            &["rev-parse", &format!("{merged}^{{tree}}")]
        ),
        tree
    );
    let pairs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM olympus.release_evidence e \
         JOIN olympus.release_candidate c ON c.id = e.candidate_id \
         WHERE c.run_id = $1 AND e.kind = 'pair'",
    )
    .bind(snapshot.run.as_uuid())
    .fetch_one(&db.admin)
    .await
    .expect("count the pairs");
    assert_eq!(pairs, 1);
}

/// One approval step, and no decision on it.
async fn assert_approval_pending(db: &TestDb, run: RunId) {
    let approvals: Vec<String> = sqlx::query_scalar(
        "SELECT COALESCE(a.decision::text, 'pending') FROM olympus.step s \
         LEFT JOIN olympus.approval a ON a.step_id = s.id \
         WHERE s.run_id = $1 AND s.node_key = 'approval'",
    )
    .bind(run.as_uuid())
    .fetch_all(&db.admin)
    .await
    .expect("read the approvals");
    assert_eq!(approvals, ["pending"]);
}

/// Everything of `before` is present and equal in `after`, and nothing was published twice.
async fn assert_retained(db: &TestDb, before: &Snapshot, after: &Snapshot, world: &World) {
    assert!(!before.steps.is_empty());
    assert_eq!(
        before.branches.len(),
        2,
        "branches existed before the restart"
    );
    assert_eq!(
        before.verdicts.len(),
        2,
        "verdicts existed before the restart"
    );
    assert!(!before.artifacts.is_empty());
    assert_eq!(after.run, before.run);
    assert_eq!(after.task, before.task);
    for (key, id) in &before.steps {
        assert_eq!(after.steps.get(key), Some(id), "step {key:?}");
    }
    assert_eq!(after.branches, before.branches, "branch names and heads");
    for verdict in &before.verdicts {
        assert!(
            after.verdicts.contains(verdict),
            "verdict {} changed or is gone",
            verdict.id
        );
    }
    for (id, name) in &before.artifacts {
        assert_eq!(after.artifacts.get(id), Some(name), "artifact {name}");
    }

    let integration = integration_branch_name(TASK_KEY, after.run).expect("a branch name");
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT role, head_ref FROM olympus.pull_request WHERE run_id = $1")
            .bind(after.run.as_uuid())
            .fetch_all(&db.admin)
            .await
            .expect("read the pull requests");
    assert_eq!(rows, [("integration".to_owned(), integration.clone())]);
    let pulls = world.github().pull_requests(REPOSITORY);
    assert_eq!(pulls.len(), 1, "{pulls:?}");
    assert_eq!(pulls[0]["head"]["ref"], json!(integration));
    let dispatches = world.github().dispatches();
    assert_eq!(dispatches.len(), 2, "CI and the build: {dispatches:?}");
}

async fn assert_one_rework(db: &TestDb, snapshot: &Snapshot) {
    let rework: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT node_key, route, category FROM olympus.rework_decision \
         WHERE run_id = $1 AND route <> 'pass'",
    )
    .bind(snapshot.run.as_uuid())
    .fetch_all(&db.admin)
    .await
    .expect("read the rework");
    assert_eq!(
        rework,
        [(
            "gate_implementation".to_owned(),
            "developer".to_owned(),
            Some("implementation".to_owned())
        )]
    );
    assert_eq!(steps_of(snapshot, "developer"), [0, 1]);
    let developer = jobs(db, snapshot.run)
        .await
        .into_iter()
        .filter(|(_, role, ..)| role == "developer")
        .map(|(_, _, _, iteration, outcome)| (iteration, outcome))
        .collect::<Vec<_>>();
    let succeeded = Some("succeeded".to_owned());
    assert_eq!(developer, [(0, succeeded.clone()), (1, succeeded)]);
    let runs: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM olympus.run WHERE task_id = $1")
        .bind(snapshot.task.as_uuid())
        .fetch_all(&db.admin)
        .await
        .expect("read the runs of the task");
    assert_eq!(
        runs,
        [snapshot.run.as_uuid()],
        "the rework stays in the run"
    );
}

async fn assert_qa_not_rerun(db: &TestDb, snapshot: &Snapshot) {
    assert_eq!(steps_of(snapshot, "qa"), [0]);
    assert_eq!(step_statuses(db, snapshot.run, "qa").await, ["succeeded"]);
    let qa = jobs(db, snapshot.run)
        .await
        .into_iter()
        .filter(|(_, role, ..)| role == "qa")
        .map(|(.., outcome)| outcome)
        .collect::<Vec<_>>();
    assert_eq!(qa, [Some("succeeded".to_owned())], "one QA Job");
    assert_eq!(snapshot.branches["qa"].heads.len(), 1, "the QA head stays");
    assert_eq!(steps_of(snapshot, "context"), [0]);
    assert_eq!(steps_of(snapshot, "analysis"), [0]);
}

async fn assert_no_production_mutation(
    db: &TestDb,
    project: ProjectId,
    snapshot: &Snapshot,
    report_value: &Value,
    dirs: &Dirs,
    world: &World,
) {
    assert_eq!(report_value["production_mutations"], json!(0));
    let deploy = step_statuses(db, snapshot.run, "deploy").await;
    assert!(
        deploy.iter().all(|status| status == "pending"),
        "{deploy:?}"
    );
    assert_eq!(
        step_statuses(db, snapshot.run, "approval").await,
        ["waiting"]
    );
    let status: String = sqlx::query_scalar("SELECT status::text FROM olympus.run WHERE id = $1")
        .bind(snapshot.run.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("read the run");
    assert_eq!(status, "running");
    for pull in world.github().pull_requests(REPOSITORY) {
        assert_eq!(pull["merged"], json!(true), "{pull}");
    }
    for call in world.github().calls() {
        assert_eq!(call.repository, REPOSITORY, "{call:?}");
    }
    for dispatch in world.github().dispatches() {
        assert_eq!(dispatch.workflow, "candidate-build.yml", "{dispatch:?}");
    }

    // A count of zero means something only if the report sees a mutation: add a deploy
    // operation and an approval after every other check, and ask again.
    let step = snapshot.steps[&("approval".to_owned(), 0)];
    sqlx::query(
        "INSERT INTO olympus.operation (id, project_id, run_id, step_id, operation_key, kind, \
         request, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'agent-slice-probe', 'deploy', '{}', now(), now())",
    )
    .bind(Uuid::now_v7())
    .bind(project.as_uuid())
    .bind(snapshot.run.as_uuid())
    .bind(step)
    .execute(&db.admin)
    .await
    .expect("insert the probe operation");
    sqlx::query(
        "INSERT INTO olympus.approval (id, project_id, run_id, step_id, node_key, decision, \
         subject, decided_by, decided_at) \
         VALUES ($1, $2, $3, $4, 'approval', 'approved', '{}', 'agent-slice-probe', now())",
    )
    .bind(Uuid::now_v7())
    .bind(project.as_uuid())
    .bind(snapshot.run.as_uuid())
    .bind(step)
    .execute(&db.admin)
    .await
    .expect("insert the probe approval");
    let probed = within("the probed report", report(&db.admin, dirs, snapshot.run))
        .await
        .expect("the report");
    assert_eq!(
        probed["production_mutations"],
        json!(2),
        "the report counts a deploy operation and an approval"
    );
}

/// `report.json` goes to `OLYMPUS_SLICE_REPORT_DIR`, else to `target/agent-slice`.
fn write_report(value: &Value) -> Value {
    let dir = std::env::var_os("OLYMPUS_SLICE_REPORT_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/agent-slice"),
        PathBuf::from,
    );
    std::fs::create_dir_all(&dir).expect("create the report directory");
    let path = dir.join("report.json");
    let text = serde_json::to_string_pretty(value).expect("serialize the report");
    std::fs::write(&path, text).expect("write the report");
    let written = std::fs::read_to_string(&path).expect("read the report");
    serde_json::from_str(&written).expect("the report is JSON")
}

fn list<'a>(report: &'a Value, key: &str) -> &'a [Value] {
    report[key]
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` is an array in {report}"))
}

fn texts(report: &Value, key: &str, field: &str) -> BTreeSet<String> {
    list(report, key)
        .iter()
        .map(|entry| {
            let text = entry[field].as_str().unwrap_or_default();
            assert!(!text.is_empty(), "`{key}[].{field}` is empty in {entry}");
            text.to_owned()
        })
        .collect()
}

/// The report has every key and tells what the database and the fake GitHub hold.
async fn assert_report(db: &TestDb, snapshot: &Snapshot, value: &Value, world: &World) {
    let keys: BTreeSet<&str> = value
        .as_object()
        .expect("the report is an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "task_id",
            "run_id",
            "run_status",
            "steps",
            "attempts",
            "branches",
            "verdicts",
            "artifacts",
            "rework",
            "pull_requests",
            "restart",
            "live_provider",
            "production_mutations",
        ])
    );
    assert_eq!(value["task_id"], json!(snapshot.task.as_uuid().to_string()));
    assert_eq!(value["run_id"], json!(snapshot.run.as_uuid().to_string()));
    assert_eq!(value["run_status"], json!("running"));

    let steps: BTreeSet<String> = snapshot.steps.values().map(Uuid::to_string).collect();
    assert_eq!(texts(value, "steps", "step_id"), steps);
    for step in list(value, "steps") {
        let key = (
            step["node_key"].as_str().unwrap_or_default().to_owned(),
            i32::try_from(step["iteration"].as_i64().expect("an iteration")).expect("small"),
        );
        let id = snapshot.steps.get(&key).map(Uuid::to_string);
        assert_eq!(step["step_id"].as_str(), id.as_deref(), "{step}");
        assert!(step["status"].is_string(), "{step}");
    }

    let jobs = jobs(db, snapshot.run).await;
    let attempts: BTreeSet<String> = jobs.iter().map(|job| job.0.to_string()).collect();
    assert_eq!(texts(value, "attempts", "attempt_id"), attempts);
    for (attempt, _, node, iteration, outcome) in &jobs {
        let entry = list(value, "attempts")
            .iter()
            .find(|entry| entry["attempt_id"] == json!(attempt.to_string()))
            .expect("the attempt");
        assert_eq!(entry["node_key"], json!(node));
        assert_eq!(entry["iteration"], json!(iteration));
        assert_eq!(entry["outcome"], json!(outcome));
    }

    for (role, branch) in &snapshot.branches {
        assert_eq!(
            value["branches"][role],
            json!({"branch": branch.branch, "base_sha": branch.base_sha, "head_sha": branch.head()}),
            "{role}"
        );
    }
    assert_eq!(list(value, "verdicts").len(), snapshot.verdicts.len());
    for verdict in &snapshot.verdicts {
        let expected = json!({
            "id": verdict.id.to_string(),
            "developer_sha": verdict.developer_sha,
            "qa_sha": verdict.qa_sha,
            "composed_tree_sha": verdict.composed_tree_sha,
            "evidence_artifact_id": verdict.evidence_artifact_id.as_uuid().to_string(),
        });
        assert!(
            list(value, "verdicts").contains(&expected),
            "{expected} is not in {}",
            value["verdicts"]
        );
    }
    let artifacts: BTreeSet<String> = snapshot.artifacts.keys().map(Uuid::to_string).collect();
    assert_eq!(texts(value, "artifacts", "id"), artifacts);
    for artifact in list(value, "artifacts") {
        let id: Uuid = artifact["id"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .expect("an artifact id");
        assert_eq!(artifact["name"].as_str(), Some(&*snapshot.artifacts[&id]));
    }

    let [rework] = list(value, "rework") else {
        panic!("one rework, not {}", value["rework"]);
    };
    assert_eq!(rework["gate"], json!("gate_implementation"));
    assert_eq!(rework["route"], json!("developer"));
    assert_eq!(rework["category"], json!("implementation"));
    assert!(rework["iteration"].is_u64(), "{rework}");

    let pulls = world.github().pull_requests(REPOSITORY);
    let expected: Vec<Value> = pulls
        .iter()
        .map(|pull| json!({"number": pull["number"], "head_sha": pull["head"]["sha"]}))
        .collect();
    assert_eq!(value["pull_requests"], json!(expected));
    assert_eq!(
        value["restart"],
        json!({"orchestrator_restarts": 1, "api_restarts": 0})
    );
    assert!(
        value["live_provider"]
            .as_str()
            .is_some_and(|text| text.starts_with("skipped")),
        "{}",
        value["live_provider"]
    );

    let text = value.to_string();
    let tokens = world.github().issued_tokens();
    assert!(!tokens.is_empty(), "GitHub issued a token");
    for token in tokens {
        assert!(!text.contains(&token), "the report holds a token");
    }
    assert!(!text.contains("PRIVATE KEY"), "the report holds a key");
}

fn start_command(project: ProjectId, task: TaskId, source_revision: &str) -> StartRunCommand {
    StartRunCommand {
        project_id: project,
        request_key: RequestKey::try_from("agent-slice-1").expect("a request key"),
        task_id: task,
        expected_task_revision: 1,
        workflow_key: "default".to_owned(),
        expected_workflow_revision: None,
        source_revision: source_revision.to_owned(),
        role_policy: serde_json::from_value(json!({"schema_version": 1, "roles": {}}))
            .expect("a role policy"),
        budget: serde_json::from_value(json!({
            "schema_version": 1,
            "max_wall_clock_ms": 14_400_000,
            "max_attempts_per_step": 3,
            "max_cost_usd_micros": null
        }))
        .expect("a budget"),
        route: serde_json::from_value(json!({
            "schema_version": 1,
            "kind": "production_only",
            "targets": ["production"]
        }))
        .expect("a route"),
        actor: Actor::System,
    }
}

// The orchestrator, the fake GitHub and its CI completer run beside blocking `git` calls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agent_slice_keeps_evidence_across_restart() {
    olympus_testkit::git::require_git();
    let db = TestDb::fresh().await;
    let project = create_project_with_default_workflow(
        &db.app,
        &SystemClock,
        PROJECT_SLUG,
        "Constant Learning",
        &Actor::System,
    )
    .await
    .expect("create the project");
    let task = fixtures::insert_task(&db, project, TASK_KEY, "Seed task").await;
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let dirs = Dirs {
        work: scratch.path().join("work"),
        artifacts: scratch.path().join("artifacts"),
    };
    std::fs::create_dir_all(&dirs.work).expect("create the work directory");
    std::fs::create_dir_all(&dirs.artifacts).expect("create the artifact root");

    let world = within(
        "the start of the world",
        World::start(db.app.clone(), db.admin.clone(), dirs.clone()),
    )
    .await
    .expect("start the world");
    let info = world.info().clone();
    assert_eq!(info.project_id, project);

    // What the `orchestrator` process of the example reads.
    let written = std::fs::read_to_string(dirs.work.join("world.json")).expect("read world.json");
    let written = serde_json::from_str(&written).expect("world.json is JSON");
    let read = WorldInfo::from_json(&written).expect("read the world");
    assert_eq!(read.to_json(), info.to_json());
    assert_eq!(read.project_id, info.project_id);
    assert_eq!(read.source_revision, info.source_revision);
    let key_path = dirs.work.join("github-app.pem");
    let key = std::fs::read_to_string(&key_path).expect("read the app key");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_path)
            .expect("the key")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "the key is private");
    }

    let url = db.url_for("olympus_app", &db.name);
    let first = Orchestrator::start(&url, &dirs, &info, &key);
    let command = start_command(project, task.id, &info.source_revision);
    let run = within(
        "the start of the run",
        start_run(&db.app, &SystemClock, command),
    )
    .await
    .expect("start the run")
    .run
    .id;

    wait_for(
        "the ci_pending deferral of ci",
        &db,
        run,
        "SELECT count(*) FROM olympus.execution_history h JOIN olympus.step s ON s.id = h.step_id \
         WHERE h.run_id = $1 AND s.node_key = 'ci' \
         AND h.event_name = 'workflow.step.deferred' AND h.cause = 'ci_pending'",
        &first,
    )
    .await;
    let before = capture(&db, project, run).await;
    let report_before = within("the first report", report(&db.admin, &dirs, run))
        .await
        .expect("the report");
    first.stop().await;
    let ci = step_statuses(&db, run, "ci").await;
    assert_eq!(ci, ["ready"], "the restart happens while ci is deferred");

    let second = Orchestrator::start(&url, &dirs, &info, &key);
    wait_for(
        "the waiting approval",
        &db,
        run,
        "SELECT count(*) FROM olympus.step \
         WHERE run_id = $1 AND node_key = 'approval' AND status = 'waiting'",
        &second,
    )
    .await;
    second.stop().await;

    let after = capture(&db, project, run).await;
    let mut final_report = within("the last report", report(&db.admin, &dirs, run))
        .await
        .expect("the report");
    final_report["restart"] = json!({"orchestrator_restarts": 1, "api_restarts": 0});
    let final_report = write_report(&final_report);

    assert_role_branches(&after, &dirs, &info);
    assert_pinned_pair(&db, &after, &dirs).await;
    assert_artifacts(&db, project, &after, &dirs).await;
    assert_retained(&db, &before, &after, &world).await;
    assert_same_attempts(&before, &after);
    assert_github_file(&dirs, run, &world);
    assert_verified_merge(&db, &after, &world).await;
    assert_approval_pending(&db, run).await;
    for (key, field) in [
        ("steps", "step_id"),
        ("attempts", "attempt_id"),
        ("verdicts", "id"),
        ("artifacts", "id"),
    ] {
        let kept = texts(&report_before, key, field);
        assert!(!kept.is_empty(), "the first report has {key}");
        assert!(
            kept.is_subset(&texts(&final_report, key, field)),
            "the last report lost an id of {key}"
        );
    }
    assert_one_rework(&db, &after).await;
    assert_qa_not_rerun(&db, &after).await;
    assert_report(&db, &after, &final_report, &world).await;
    assert_no_production_mutation(&db, project, &after, &final_report, &dirs, &world).await;
}
