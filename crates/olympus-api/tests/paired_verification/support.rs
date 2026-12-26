//! What the tests of this binary add to the world of `scoped_tools`: the analyst's brief and
//! the pins of both roles, a scripted check runner, a composition port that can replace one
//! answer, a ledger that can stop at one point, and reads of the new rows.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use chrono::TimeDelta;
use olympus_app::{
    artifacts::{ArtifactCatalog, store::ArtifactStore},
    execution::{AdapterError, Claim},
    verification::{
        VerificationPorts, VerificationService, VerifyError,
        ports::{
            CheckRequest, CheckRunner, CheckRunnerError, CompositionRepository, Inserted, Merge,
            NewFinding, NewVerdict, VerificationInputs, VerificationLedger,
            VerificationLedgerError,
        },
    },
    workflow::{
        analyst_brief::{BriefSubmission, SubmitBrief},
        attempt_pin::AttemptInputs,
        context_pack::{ContextPackSubmission, SubmitContextPack},
        ledger::AnalystBriefRow,
    },
    worktrees::{
        ports::{RoleBranches, WorktreeGitError, WorktreeRepository},
        roles::RoleWorktrees,
    },
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    evidence::{CheckReport, CheckResult, ExitKind, TreeEntry, VerdictRow},
    ids::{AttemptId, ProjectId, RunId},
    redact::Redactor,
    workflow::{
        analyst_brief::BriefDoc, context_pack::ContextPackDoc, roles::Role, scope::ScopeRules,
    },
};
use olympus_integrations::{git::GitRepoReader, worktrees::GitWorktrees};
use olympus_postgres::{
    PgArtifactCatalog,
    evidence::PgVerificationLedger,
    workflow::{
        attempt_pin::PgAttemptInputs, context_pack::PgBriefLedger, role_branch::PgRoleBranches,
    },
};
use serde_json::{Value, json};
use sqlx::Row;
use tempfile::TempDir;
use tokio::sync::{Barrier, Notify};
use uuid::Uuid;

#[path = "../scoped_tools/support.rs"]
#[allow(dead_code)]
mod world;

pub use world::{REPO, World, actor, git};

pub const COMMANDS: [&str; 2] = ["cargo test", "cargo clippy"];
pub const RUNNER: &str = "fixture-runner";
pub const EXISTING_CHECK: &str = "tests/acceptance/existing.rs";
pub const DEVELOPER_FILE: (&str, &str) = ("src/feature.rs", "pub fn feature() {}\n");
pub const QA_FILE: (&str, &str) = ("tests/acceptance/feature.rs", "#[test]\nfn feature() {}\n");

/// Equality that holds whether an error keeps its row boxed or not.
pub fn same(left: &VerdictRow, right: &VerdictRow) -> bool {
    left == right
}

/// A point where the code under test waits for the test.
#[derive(Default)]
pub struct Gate {
    entered: Notify,
    released: Notify,
}

impl Gate {
    async fn pass(&self) {
        self.entered.notify_one();
        self.released.notified().await;
    }

    pub async fn entered(&self) {
        self.entered.notified().await;
    }

    pub fn release(&self) {
        self.released.notify_one();
    }
}

/// Runs `work` until it waits at the gate. Work that ends before is a failure.
pub async fn stop_at<T: std::fmt::Debug>(
    gate: &Gate,
    work: &mut (impl Future<Output = T> + Unpin),
) {
    tokio::select! {
        early = work => panic!("ended before the gate: {early:?}"),
        () = gate.entered() => {}
    }
}

pub fn result(command: &str, exit_kind: ExitKind, exit_code: i32) -> CheckResult {
    CheckResult {
        command: command.to_owned(),
        exit_kind,
        exit_code: Some(exit_code),
        duration_ms: 5,
        stdout_tail: String::new(),
        stderr_tail: String::new(),
        skipped_tests: Vec::new(),
    }
}

/// One `Ok` result for each command of the pack.
pub fn passing_report() -> CheckReport {
    CheckReport {
        environment: RUNNER.to_owned(),
        results: COMMANDS
            .iter()
            .map(|command| result(command, ExitKind::Ok, 0))
            .collect(),
    }
}

/// The passing report with the last command ending as given.
pub fn report_ending(exit_kind: ExitKind, exit_code: i32) -> CheckReport {
    let mut report = passing_report();
    report.results[1] = result(COMMANDS[1], exit_kind, exit_code);
    report
}

/// What the runner was asked to check.
#[derive(Debug, Clone)]
pub struct Seen {
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub attempt_id: AttemptId,
    pub step_id: olympus_domain::ids::StepId,
    pub slug: String,
    pub mirror_dir: PathBuf,
    pub commit_sha: String,
    pub tree_sha: String,
    pub commands: Vec<String>,
}

#[derive(Clone)]
enum Hold {
    Gate(Arc<Gate>),
    Barrier(Arc<Barrier>),
}

#[derive(Default)]
pub struct ScriptedRunner {
    seen: Mutex<Vec<Seen>>,
    answers: Mutex<VecDeque<Result<CheckReport, CheckRunnerError>>>,
    hold: Mutex<Option<Hold>>,
}

impl ScriptedRunner {
    pub fn answer(&self, answer: Result<CheckReport, CheckRunnerError>) {
        self.answers.lock().expect("answers").push_back(answer);
    }

    /// The next runs wait at the returned gate until `unblock`.
    pub fn block(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        *self.hold.lock().expect("hold") = Some(Hold::Gate(gate.clone()));
        gate
    }

    /// Runs end only when `parties` of them have started.
    pub fn meet(&self, parties: usize) {
        *self.hold.lock().expect("hold") = Some(Hold::Barrier(Arc::new(Barrier::new(parties))));
    }

    pub fn unblock(&self) {
        *self.hold.lock().expect("hold") = None;
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("seen").clone()
    }

    pub fn runs(&self) -> usize {
        self.seen.lock().expect("seen").len()
    }
}

#[async_trait]
impl CheckRunner for ScriptedRunner {
    async fn run(&self, request: &CheckRequest) -> Result<CheckReport, CheckRunnerError> {
        self.seen.lock().expect("seen").push(Seen {
            project_id: request.project_id,
            run_id: request.run_id,
            attempt_id: request.attempt_id,
            step_id: request.step_id,
            slug: request.slug.clone(),
            mirror_dir: request.mirror_dir.clone(),
            commit_sha: request.commit_sha.clone(),
            tree_sha: request.tree_sha.clone(),
            commands: request.commands.clone(),
        });
        let hold = self.hold.lock().expect("hold").clone();
        match hold {
            Some(Hold::Gate(gate)) => gate.pass().await,
            Some(Hold::Barrier(barrier)) => {
                barrier.wait().await;
            }
            None => {}
        }
        let answer = self.answers.lock().expect("answers").pop_front();
        answer.unwrap_or_else(|| Ok(passing_report()))
    }
}

/// `GitWorktrees`, with one answer replaced on request.
pub struct FakeComposition {
    real: GitWorktrees,
    conflicts: Mutex<Option<Vec<String>>>,
    /// The QA commit, whose entries stay true. Every other object gets an altered first entry.
    tampered_beside: Mutex<Option<String>>,
}

impl FakeComposition {
    pub fn conflict_on(&self, paths: Vec<String>) {
        *self.conflicts.lock().expect("conflicts") = Some(paths);
    }

    pub fn tamper_composed(&self, qa_sha: &str) {
        *self.tampered_beside.lock().expect("tampered") = Some(qa_sha.to_owned());
    }
}

#[async_trait]
impl CompositionRepository for FakeComposition {
    async fn merge_tree(
        &self,
        slug: &str,
        base_sha: &str,
        developer_sha: &str,
        qa_sha: &str,
    ) -> Result<Merge, WorktreeGitError> {
        let conflicts = self.conflicts.lock().expect("conflicts").clone();
        match conflicts {
            Some(paths) => Ok(Merge::Conflicts(paths)),
            None => {
                self.real
                    .merge_tree(slug, base_sha, developer_sha, qa_sha)
                    .await
            }
        }
    }

    async fn commit_tree(
        &self,
        slug: &str,
        tree_sha: &str,
        parents: &[String],
        message: &str,
    ) -> Result<String, WorktreeGitError> {
        self.real
            .commit_tree(slug, tree_sha, parents, message)
            .await
    }

    async fn pin(
        &self,
        slug: &str,
        reference: &str,
        commit_sha: &str,
    ) -> Result<(), WorktreeGitError> {
        self.real.pin(slug, reference, commit_sha).await
    }

    async fn resolve(
        &self,
        slug: &str,
        reference: &str,
    ) -> Result<Option<(String, String)>, WorktreeGitError> {
        self.real.resolve(slug, reference).await
    }

    async fn entries(
        &self,
        slug: &str,
        commit_sha: &str,
        prefixes: &[String],
    ) -> Result<Vec<TreeEntry>, WorktreeGitError> {
        let mut entries = self.real.entries(slug, commit_sha, prefixes).await?;
        let qa = self.tampered_beside.lock().expect("tampered").clone();
        if qa.is_some_and(|qa| qa != commit_sha)
            && let Some(first) = entries.first_mut()
        {
            first.object_id = "c".repeat(40);
        }
        Ok(entries)
    }
}

/// The PostgreSQL ledger, which waits at a gate once before the chosen method.
pub struct PausingLedger {
    real: PgVerificationLedger,
    by_run: Mutex<Option<Arc<Gate>>>,
    insert: Mutex<Option<Arc<Gate>>>,
}

impl PausingLedger {
    pub fn pause_by_run(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        *self.by_run.lock().expect("gate") = Some(gate.clone());
        gate
    }

    pub fn pause_insert(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        *self.insert.lock().expect("gate") = Some(gate.clone());
        gate
    }
}

async fn wait_at(point: &Mutex<Option<Arc<Gate>>>) {
    let gate = point.lock().expect("gate").take();
    if let Some(gate) = gate {
        gate.pass().await;
    }
}

#[async_trait]
impl VerificationLedger for PausingLedger {
    async fn inputs(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<VerificationInputs>, VerificationLedgerError> {
        self.real.inputs(project, run).await
    }

    async fn for_inputs(
        &self,
        run: RunId,
        brief: Uuid,
        developer_sha: &str,
        qa_sha: &str,
    ) -> Result<Option<VerdictRow>, VerificationLedgerError> {
        self.real
            .for_inputs(run, brief, developer_sha, qa_sha)
            .await
    }

    async fn by_run(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Vec<VerdictRow>, VerificationLedgerError> {
        wait_at(&self.by_run).await;
        self.real.by_run(project, run).await
    }

    async fn get(
        &self,
        project: ProjectId,
        id: Uuid,
    ) -> Result<Option<VerdictRow>, VerificationLedgerError> {
        self.real.get(project, id).await
    }

    async fn insert(
        &self,
        actor: &olympus_domain::domain::actor::Actor,
        claim: &Claim,
        new: NewVerdict,
    ) -> Result<Inserted, VerificationLedgerError> {
        wait_at(&self.insert).await;
        self.real.insert(actor, claim, new).await
    }

    async fn record_finding(
        &self,
        claim: &Claim,
        finding: NewFinding,
    ) -> Result<(), VerificationLedgerError> {
        self.real.record_finding(claim, finding).await
    }

    async fn open_integration_push(
        &self,
        run: RunId,
    ) -> Result<Vec<String>, VerificationLedgerError> {
        self.real.open_integration_push(run).await
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub kind: String,
    pub severity: String,
    pub summary: String,
    pub detail: Value,
    pub step_id: Uuid,
    pub attempt_id: Uuid,
}

/// The world of `scoped_tools` with revision 1 of the brief pinned by both roles. The claim of
/// the verification step is `world.integration`.
pub struct Paired {
    pub world: World,
    pub runner: Arc<ScriptedRunner>,
    pub composition: Arc<FakeComposition>,
    pub ledger: Arc<PausingLedger>,
    pub brief: AnalystBriefRow,
    pub task_id: Uuid,
    pub catalog: Arc<PgArtifactCatalog>,
    pub store: Arc<PvcStore>,
    _artifacts: TempDir,
}

impl Paired {
    pub async fn new() -> Self {
        let world = World::new().await;
        let artifacts = TempDir::new().expect("artifact directory");
        let store = Arc::new(
            PvcStore::open(artifacts.path().to_path_buf())
                .await
                .expect("artifact store"),
        );
        let catalog = Arc::new(PgArtifactCatalog::new(world.db.app.clone()));
        let task_id: Uuid = sqlx::query_scalar("SELECT task_id FROM olympus.run WHERE id = $1")
            .bind(world.developer.run_id.as_uuid())
            .fetch_one(&world.db.admin)
            .await
            .expect("read the task");

        let ledger = Arc::new(PgBriefLedger::new(
            world.db.app.clone(),
            world.clock.clone(),
        ));
        let pack = ContextPackSubmission::new(
            ledger.clone(),
            catalog.clone(),
            store.clone(),
            Arc::new(GitRepoReader::new(world.mirror_dir())),
            world.clock.clone(),
        )
        .execute(
            &actor(),
            SubmitContextPack {
                project_id: world.developer.project_id,
                run_id: world.developer.run_id,
                explorer_attempt_id: None,
                doc: pack_doc(&world.main),
            },
        )
        .await
        .expect("submit the context pack");
        let brief =
            BriefSubmission::new(ledger, catalog.clone(), store.clone(), world.clock.clone())
                .execute(&actor(), brief_command(&world, task_id, pack.id, None))
                .await
                .expect("submit the brief");

        let inputs = PgAttemptInputs::new(world.db.app.clone(), world.clock.clone());
        for (claim, role) in [(&world.developer, Role::Developer), (&world.qa, Role::Qa)] {
            inputs
                .pin_attempt_inputs(claim, role, &world.main)
                .await
                .expect("pin the inputs");
        }
        let composition = Arc::new(FakeComposition {
            real: GitWorktrees::new(&world.settings),
            conflicts: Mutex::new(None),
            tampered_beside: Mutex::new(None),
        });
        let pausing = Arc::new(PausingLedger {
            real: PgVerificationLedger::new(world.db.app.clone(), world.clock.clone()),
            by_run: Mutex::new(None),
            insert: Mutex::new(None),
        });
        Self {
            world,
            runner: Arc::new(ScriptedRunner::default()),
            composition,
            ledger: pausing,
            brief,
            task_id,
            catalog,
            store,
            _artifacts: artifacts,
        }
    }

    pub fn roles(&self) -> Arc<dyn RoleBranches> {
        Arc::new(PgRoleBranches::new(
            self.world.db.app.clone(),
            self.world.clock.clone(),
        ))
    }

    pub fn service(&self) -> VerificationService {
        self.service_with(self.runner.clone())
    }

    pub fn service_with(&self, runner: Arc<dyn CheckRunner>) -> VerificationService {
        let git: Arc<dyn WorktreeRepository> = Arc::new(GitWorktrees::new(&self.world.settings));
        let catalog: Arc<dyn ArtifactCatalog> = self.catalog.clone();
        let store: Arc<dyn ArtifactStore> = self.store.clone();
        let ports = VerificationPorts {
            ledger: self.ledger.clone(),
            roles: self.roles(),
            worktrees: Arc::new(RoleWorktrees::new(self.roles(), git.clone())),
            git,
            composition: self.composition.clone(),
            catalog,
            store,
            runner,
            tools: Arc::new(self.world.ledger()),
        };
        let redactor = Redactor {
            registry: self.world.registry.clone(),
        };
        VerificationService::new(
            ports,
            ScopeRules::default_acceptance(),
            redactor,
            self.world.clock.clone(),
        )
    }

    pub async fn verify(&self) -> Result<VerdictRow, VerifyError> {
        self.service()
            .verify_pair(&actor(), &self.world.integration)
            .await
    }

    pub async fn passed(&self) -> VerdictRow {
        self.verify().await.expect("a verdict")
    }

    /// Records new work of both roles and returns their heads.
    pub async fn both_work(&self) -> (String, String) {
        use olympus_domain::tools::OperationRole;
        let developer = self
            .world
            .work(OperationRole::Developer, &[DEVELOPER_FILE])
            .await;
        let qa = self.world.work(OperationRole::Qa, &[QA_FILE]).await;
        (developer, qa)
    }

    /// Records work of `first`, then work of the other role whose history holds it and whose
    /// net difference to the base is its own files only. Returns `(developer, qa)`.
    pub async fn work_on_top_of(&self, first: Role) -> (String, String) {
        use olympus_domain::tools::OperationRole;
        let developer_files: [(&str, &str); 2] = [
            ("src/lib.rs", "pub fn answer() -> u32 {\n    43\n}\n"),
            DEVELOPER_FILE,
        ];
        let qa_files: [(&str, &str); 2] =
            [(EXISTING_CHECK, "#[test]\nfn stricter() {}\n"), QA_FILE];
        let (roles, earlier, later) = match first {
            Role::Developer => (
                (OperationRole::Developer, OperationRole::Qa),
                developer_files,
                qa_files,
            ),
            _ => (
                (OperationRole::Qa, OperationRole::Developer),
                qa_files,
                developer_files,
            ),
        };
        let head = self.world.work(roles.0, &earlier).await;
        let dir = &self.world.tree(roles.1).path;
        git(dir, &["merge", "--quiet", "--ff-only", &head]);
        // The first file of each role exists at the base, the second is new.
        git(
            dir,
            &["checkout", "--quiet", &self.world.main, "--", earlier[0].0],
        );
        git(dir, &["rm", "--quiet", earlier[1].0]);
        let top = self.world.work(roles.1, &later).await;
        let changed = git(dir, &["diff", "--name-only", &self.world.main, &top]);
        let mut own: Vec<&str> = later.iter().map(|(path, _)| *path).collect();
        own.sort_unstable();
        assert_eq!(changed.lines().collect::<Vec<_>>(), own);
        match first {
            Role::Developer => (head, top),
            _ => (top, head),
        }
    }

    /// Every file of both roles is in the composed commit as its owner wrote it.
    pub fn assert_both_contributions(&self, verdict: &VerdictRow) {
        let blob =
            |commit: &str, path: &str| self.mirror_git(&["rev-parse", &format!("{commit}:{path}")]);
        for (head, paths) in [
            (&verdict.developer_sha, ["src/lib.rs", DEVELOPER_FILE.0]),
            (&verdict.qa_sha, [EXISTING_CHECK, QA_FILE.0]),
        ] {
            for path in paths {
                assert_eq!(
                    blob(&verdict.composed_commit_sha, path),
                    blob(head, path),
                    "{path}"
                );
            }
        }
    }

    /// Stores a head without the checks of its role.
    pub async fn insert_head(&self, role: Role, head: &str) {
        let done = sqlx::query(
            "INSERT INTO olympus.role_branch_head \
             (id, project_id, role_branch_id, head_sha, files_changed, recorded_by, recorded_at) \
             SELECT $1, project_id, id, $2, 1, 'fixture', $3 FROM olympus.role_branch \
             WHERE run_id = $4 AND role = $5",
        )
        .bind(Uuid::now_v7())
        .bind(head)
        .bind(self.world.now())
        .bind(self.world.developer.run_id.as_uuid())
        .bind(role.as_str())
        .execute(&self.world.db.admin)
        .await
        .expect("insert a head");
        assert_eq!(done.rows_affected(), 1);
    }

    /// Submits revision 2 of the brief.
    pub async fn revise_brief(&self) -> AnalystBriefRow {
        let ledger = Arc::new(PgBriefLedger::new(
            self.world.db.app.clone(),
            self.world.clock.clone(),
        ));
        BriefSubmission::new(
            ledger,
            self.catalog.clone(),
            self.store.clone(),
            self.world.clock.clone(),
        )
        .execute(
            &actor(),
            brief_command(
                &self.world,
                self.task_id,
                self.brief.context_pack_id,
                Some(1),
            ),
        )
        .await
        .expect("revise the brief")
    }

    /// A second attempt of the step of `claim`, which takes over the lease.
    pub async fn next_attempt(&self, claim: &Claim) -> Claim {
        let mut next = claim.clone();
        next.attempt_id = AttemptId(Uuid::now_v7());
        next.attempt_no += 1;
        next.fencing_token += 1;
        sqlx::query("UPDATE olympus.step SET fencing_token = $1, attempt_count = $2 WHERE id = $3")
            .bind(next.fencing_token)
            .bind(next.attempt_no)
            .bind(next.step_id.as_uuid())
            .execute(&self.world.db.admin)
            .await
            .expect("fence the step");
        sqlx::query(
            "INSERT INTO olympus.attempt (id, project_id, run_id, step_id, attempt_no, \
             iteration, fencing_token, worker_id, status, started_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'started', $9)",
        )
        .bind(next.attempt_id.as_uuid())
        .bind(next.project_id.as_uuid())
        .bind(next.run_id.as_uuid())
        .bind(next.step_id.as_uuid())
        .bind(next.attempt_no)
        .bind(next.iteration)
        .bind(next.fencing_token)
        .bind(&next.worker_id)
        .bind(self.world.now())
        .execute(&self.world.db.admin)
        .await
        .expect("insert an attempt");
        next
    }

    /// A newer pin of `brief` for the role. A stored pin never changes.
    pub async fn repin(&self, claim: &Claim, role: Role, brief: &AnalystBriefRow) {
        self.world.clock.advance(TimeDelta::seconds(1));
        let attempt = self.next_attempt(claim).await;
        sqlx::query(
            "INSERT INTO olympus.attempt_input_pin (attempt_id, project_id, run_id, role, \
             brief_id, context_pack_id, source_revision, pinned_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(attempt.attempt_id.as_uuid())
        .bind(attempt.project_id.as_uuid())
        .bind(attempt.run_id.as_uuid())
        .bind(role.as_str())
        .bind(brief.id)
        .bind(brief.context_pack_id)
        .bind(&self.world.main)
        .bind(self.world.now())
        .execute(&self.world.db.admin)
        .await
        .expect("insert a pin");
    }

    pub fn mirror(&self) -> PathBuf {
        self.world.mirror_dir()
    }

    pub fn mirror_git(&self, args: &[&str]) -> String {
        git(&self.mirror(), args)
    }

    /// The commit that the verify ref of a verdict points to, or an empty string.
    pub fn pinned(&self, verdict: &VerdictRow) -> String {
        self.mirror_git(&[
            "for-each-ref",
            "--format=%(objectname)",
            &reference(verdict.run_id, &verdict.composed_commit_sha),
        ])
    }

    pub async fn rows(&self) -> i64 {
        self.world
            .count("SELECT count(*) FROM olympus.verification_verdict")
            .await
    }

    pub async fn findings(&self, run: RunId) -> Vec<Finding> {
        sqlx::query(
            "SELECT kind, severity::text AS severity, summary, detail, step_id, attempt_id \
             FROM olympus.finding WHERE run_id = $1 ORDER BY created_at, id",
        )
        .bind(run.as_uuid())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read findings")
        .iter()
        .map(|row| Finding {
            kind: row.get("kind"),
            severity: row.get("severity"),
            summary: row.get("summary"),
            detail: row.get("detail"),
            step_id: row.get("step_id"),
            attempt_id: row.get("attempt_id"),
        })
        .collect()
    }

    /// `(kind, detail)` of the findings of the run of the verification claim.
    pub async fn finding_details(&self) -> Vec<(String, Value)> {
        self.findings(self.world.integration.run_id)
            .await
            .into_iter()
            .map(|finding| (finding.kind, finding.detail))
            .collect()
    }

    /// The QA entries of a commit as `git ls-tree` lists them.
    pub fn ls_tree(&self, dir: &Path, object: &str) -> Vec<TreeEntry> {
        git(
            dir,
            &[
                "ls-tree",
                "-r",
                "--full-tree",
                object,
                "--",
                "tests/acceptance/",
            ],
        )
        .lines()
        .map(|line| {
            let (meta, path) = line.split_once('\t').expect("an ls-tree line");
            let mut meta = meta.split(' ');
            let mode = meta.next().expect("a mode").to_owned();
            let object_id = meta.nth(1).expect("an object").to_owned();
            TreeEntry {
                path: path.to_owned(),
                mode,
                object_id,
            }
        })
        .collect()
    }
}

pub fn reference(run: RunId, composed: &str) -> String {
    format!("refs/olympus/verify/{run}/{composed}")
}

/// An adapter failure of the scripted runner.
pub fn unavailable() -> CheckRunnerError {
    let error: AdapterError = "no runner".into();
    CheckRunnerError::Unavailable(error)
}

fn pack_doc(source_revision: &str) -> ContextPackDoc {
    serde_json::from_value(json!({
        "schema_version": 1,
        "source_revision": source_revision,
        "files": [{"path": "src/lib.rs", "start_line": 1, "end_line": 3, "why": "Crate root."}],
        "conventions": [],
        "test_commands": COMMANDS,
        "decisions": ["ARCH-08"],
        "prior_findings": [],
        "similar_tasks": []
    }))
    .expect("a context pack")
}

fn brief_command(
    world: &World,
    task_id: Uuid,
    pack: Uuid,
    expected_current_revision: Option<i32>,
) -> SubmitBrief {
    let doc: BriefDoc = serde_json::from_value(json!({
        "schema_version": 1,
        "task_id": task_id,
        "task_revision": 1,
        "context_pack_id": pack,
        "criteria": [{"id": "AC-1", "text": "The feature works as the analyst described it."}],
        "cases": [{
            "id": "C-1",
            "criterion_ids": ["AC-1"],
            "description": "Call the feature and read its answer back.",
            "expected": "The answer is the described one."
        }],
        "interfaces": [{
            "path": "src/feature.rs",
            "symbol": "feature",
            "kind": "function",
            "signature": "pub fn feature()"
        }]
    }))
    .expect("a brief");
    SubmitBrief {
        project_id: world.developer.project_id,
        run_id: world.developer.run_id,
        analyst_attempt_id: None,
        expected_current_revision,
        reason: match expected_current_revision {
            None => "initial".to_owned(),
            Some(_) => "criteria were refined".to_owned(),
        },
        doc,
    }
}
