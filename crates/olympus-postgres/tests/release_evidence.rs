//! constant-learning-poc T4, AC-04: release candidate evidence in PostgreSQL.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use olympus_app::release::{
    EvidenceError, EvidenceOutcome, NewEvidence, NewReleaseTarget, PairEvidence, ProducerIdentity,
    ReleaseEvidence,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId, RunId},
    release::EvidenceKind,
};
use olympus_postgres::release::PgReleaseEvidence;
use olympus_testkit::{
    ManualClock, TestDb,
    fixtures::{insert_ready_steps, insert_task},
    new_id,
    release::{seed_passed_verdict, seed_release_target},
};
use serde_json::{Value, json};
use uuid::Uuid;

const TARGET: &str = "constant-learning-production";
const REPO: &str = "ghcr.io/heliospersonal/constant-learning";
const WORKFLOW: &str =
    "HeliosPersonal/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

fn digest(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

fn start() -> DateTime<Utc> {
    "2026-12-25T10:00:00Z".parse().expect("timestamp")
}

fn orchestrator() -> Actor {
    Actor::Orchestrator("orchestrator-1".into())
}

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    port: PgReleaseEvidence,
    project: ProjectId,
    run: RunId,
}

async fn project_and_run(db: &TestDb) -> (ProjectId, RunId) {
    let step = insert_ready_steps(db, 1, start()).await[0];
    let (project, run): (Uuid, Uuid) =
        sqlx::query_as("SELECT project_id, run_id FROM olympus.step WHERE id = $1")
            .bind(step.as_uuid())
            .fetch_one(&db.admin)
            .await
            .expect("fixture step");
    (ProjectId(project), RunId(run))
}

async fn world() -> World {
    let db = TestDb::fresh().await;
    let (project, run) = project_and_run(&db).await;
    seed_release_target(&db, project).await;
    let clock = Arc::new(ManualClock::new(start()));
    let port = PgReleaseEvidence::new(db.app.clone(), clock.clone());
    World {
        db,
        clock,
        port,
        project,
        run,
    }
}

fn result_of(kind: EvidenceKind, image: &str) -> Value {
    match kind {
        EvidenceKind::Build => json!({"image":REPO}),
        EvidenceKind::Tests => {
            json!({"suite":"dotnet-test","passed":3,"failed":0,"skipped":0})
        }
        EvidenceKind::Smoke => json!({"status":"passed","fixture_id":"smoke-0123456789",
            "image_digest_run":image,"health_status":200,"cleanup":"removed",
            "started_at":"2026-12-25T09:58:00Z","finished_at":"2026-12-25T09:59:00Z"}),
        EvidenceKind::Pair => json!({}),
    }
}

impl World {
    /// Evidence of build run 42, attempt 1, for source `a` and digest `1`.
    fn evidence(&self, kind: EvidenceKind) -> NewEvidence {
        NewEvidence {
            project: self.project,
            run: self.run,
            target: TARGET.into(),
            kind,
            source_sha: sha('a'),
            image_digest: digest('1'),
            producer: ProducerIdentity {
                repository: "HeliosPersonal/constant-learning".into(),
                workflow: WORKFLOW.into(),
                git_ref: "refs/heads/main".into(),
                run_id: "42".into(),
                run_attempt: 1,
            },
            result: result_of(kind, &digest('1')),
            observed_at: self.clock_now(),
        }
    }

    fn clock_now(&self) -> DateTime<Utc> {
        olympus_domain::clock::Clock::now(self.clock.as_ref())
    }

    async fn record(&self, evidence: NewEvidence) -> Result<EvidenceOutcome, EvidenceError> {
        self.port.record_evidence(evidence).await
    }

    /// Records and returns whether the candidate qualifies.
    async fn recorded(&self, evidence: NewEvidence) -> bool {
        match self.record(evidence).await {
            Ok(EvidenceOutcome::Recorded { qualified, .. }) => qualified,
            Ok(EvidenceOutcome::Duplicate { .. }) => panic!("unexpected duplicate"),
            Err(error) => panic!("evidence refused: {error:?}"),
        }
    }

    async fn producer_evidence(&self) {
        for kind in [
            EvidenceKind::Build,
            EvidenceKind::Tests,
            EvidenceKind::Smoke,
        ] {
            assert!(!self.recorded(self.evidence(kind)).await);
        }
    }

    async fn verdict(&self) -> Uuid {
        seed_passed_verdict(
            &self.db,
            self.project,
            self.run,
            &sha('c'),
            &sha('d'),
            &sha('e'),
        )
        .await
    }

    fn pair(&self, verdict_id: Uuid) -> PairEvidence {
        PairEvidence {
            project: self.project,
            run: self.run,
            merged_sha: sha('a'),
            merged_tree_sha: sha('e'),
            verdict_id,
        }
    }

    async fn record_pair(&self) -> bool {
        let pair = self.pair(self.verdict().await);
        match self.port.record_pair_evidence(&orchestrator(), pair).await {
            Ok(EvidenceOutcome::Recorded { qualified, .. }) => qualified,
            Ok(EvidenceOutcome::Duplicate { .. }) => panic!("unexpected duplicate"),
            Err(error) => panic!("pair refused: {error:?}"),
        }
    }

    async fn complete(&self) {
        self.producer_evidence().await;
        assert!(self.record_pair().await);
    }

    /// Candidate views of the target, newest first, as JSON.
    async fn views(&self) -> Vec<Value> {
        self.port
            .candidates(self.project, Some(TARGET), 100)
            .await
            .expect("candidates")
            .iter()
            .map(|view| serde_json::to_value(view).expect("view"))
            .collect()
    }

    async fn view(&self) -> Value {
        let view = self
            .port
            .run_candidate(self.project, self.run)
            .await
            .expect("run candidate")
            .expect("a candidate");
        serde_json::to_value(view).expect("view")
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count")
    }

    async fn history(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT event_name FROM olympus.execution_history WHERE run_id = $1 AND event_name LIKE 'release.%' ORDER BY seq",
        )
        .bind(self.run.as_uuid())
        .fetch_all(&self.db.admin)
        .await
        .expect("history")
    }
}

fn reasons(view: &Value) -> Value {
    view["verdict"]["reasons"].clone()
}

#[tokio::test]
async fn complete_candidate_records_all_four_kinds() {
    let world = world().await;
    world.complete().await;

    let view = world.view().await;
    assert_eq!(view["state"], "complete");
    assert_eq!(view["run_id"], world.run.to_string());
    assert_eq!(view["target"], TARGET);
    assert_eq!(view["source_sha"], sha('a'));
    assert_eq!(view["image_digest"], digest('1'));
    assert_eq!(view["target_revision"], Value::Null);
    assert_eq!(view["verdict"], json!({"qualified":true,"reasons":[]}));
    let revision = view["verification_revision"].as_str().expect("revision");
    assert_eq!(revision.len(), 64);
    assert!(revision.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
    let kinds: Vec<&str> = view["evidence"]
        .as_array()
        .expect("evidence")
        .iter()
        .map(|row| row["kind"].as_str().expect("kind"))
        .collect();
    assert_eq!(kinds, ["build", "tests", "smoke", "pair"]);
    assert_eq!(view["tests"]["passed"], 3);
    assert_eq!(view["smoke"]["image_digest"], digest('1'));
    assert_eq!(
        world.history().await,
        [
            "release.candidate.created",
            "release.evidence.recorded",
            "release.evidence.recorded",
            "release.evidence.recorded",
            "release.evidence.recorded",
            "release.candidate.completed"
        ]
    );
}

#[tokio::test]
async fn pair_evidence_uses_stored_verdict_shas() {
    let world = world().await;
    world.producer_evidence().await;
    let verdict = world.verdict().await;
    world
        .port
        .record_pair_evidence(&Actor::Owner(MemberId(new_id())), world.pair(verdict))
        .await
        .expect("owner records the pair");

    let view = world.view().await;
    assert_eq!(view["implementation_commit_sha"], sha('c'));
    assert_eq!(view["qa_commit_sha"], sha('d'));
    let stored: (String, String, String, i32, Value) = sqlx::query_as(
        "SELECT producer_repository, producer_workflow, producer_run_id, producer_run_attempt, result FROM olympus.release_evidence WHERE kind = 'pair'",
    )
    .fetch_one(&world.db.admin)
    .await
    .expect("pair row");
    assert_eq!(stored.0, "olympus");
    assert_eq!(stored.1, "olympus-orchestrator");
    assert_eq!(stored.2, "42");
    assert_eq!(stored.3, 0);
    assert_eq!(
        stored.4,
        json!({"implementation_commit_sha":sha('c'),"qa_commit_sha":sha('d'),"verdict_id":verdict.to_string()})
    );
}

#[tokio::test]
async fn pair_requires_orchestrator_or_owner() {
    let world = world().await;
    world.producer_evidence().await;
    let verdict = world.verdict().await;
    for actor in [
        Actor::Observer(MemberId(new_id())),
        Actor::Machine("olympus-admin".into()),
        Actor::System,
    ] {
        let refused = world
            .port
            .record_pair_evidence(&actor, world.pair(verdict))
            .await;
        assert!(
            matches!(refused, Err(EvidenceError::Forbidden)),
            "{actor:?}"
        );
    }
    assert_eq!(world.count("release_evidence").await, 3);
    // Pair evidence never comes through the producer path.
    let mut forged = world.evidence(EvidenceKind::Pair);
    forged.result = json!({"implementation_commit_sha":sha('c'),"qa_commit_sha":sha('d'),"verdict_id":verdict.to_string()});
    assert!(matches!(
        world.record(forged).await,
        Err(EvidenceError::Forbidden)
    ));
    assert_eq!(world.count("release_evidence").await, 3);
}

#[tokio::test]
async fn pair_of_failed_or_foreign_verdict_is_refused() {
    let world = world().await;
    world.producer_evidence().await;

    let failed = world.verdict().await;
    let mut tx = world.db.admin.begin().await.expect("begin");
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await
        .expect("allow the fixture update");
    sqlx::query("UPDATE olympus.verification_verdict SET outcome = 'fail' WHERE id = $1")
        .bind(failed)
        .execute(&mut *tx)
        .await
        .expect("fail the verdict");
    tx.commit().await.expect("commit");

    let (other_project, other_run) = project_and_run(&world.db).await;
    let foreign = seed_passed_verdict(
        &world.db,
        other_project,
        other_run,
        &sha('c'),
        &sha('d'),
        &sha('e'),
    )
    .await;

    for verdict in [failed, foreign, new_id()] {
        let refused = world
            .port
            .record_pair_evidence(&orchestrator(), world.pair(verdict))
            .await;
        assert!(matches!(refused, Err(EvidenceError::VerdictNotPassed)));
    }
    assert_eq!(world.count("release_evidence").await, 3);
}

#[tokio::test]
async fn pair_with_other_merged_tree_is_refused() {
    let world = world().await;
    world.producer_evidence().await;
    let mut pair = world.pair(world.verdict().await);
    pair.merged_tree_sha = sha('f');
    let refused = world.port.record_pair_evidence(&orchestrator(), pair).await;
    assert!(matches!(refused, Err(EvidenceError::TreeMismatch)));
    assert_eq!(world.count("release_evidence").await, 3);
}

#[tokio::test]
async fn duplicate_evidence_is_noop() {
    let world = world().await;
    let build = world.evidence(EvidenceKind::Build);
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    let again = world.record(build).await;
    assert!(
        matches!(again, Ok(EvidenceOutcome::Duplicate { .. })),
        "replay must be a duplicate"
    );
    assert_eq!(world.count("release_candidate").await, 1);
    assert_eq!(world.count("release_evidence").await, 1);
    assert_eq!(
        world.history().await,
        ["release.candidate.created", "release.evidence.recorded"]
    );
}

#[tokio::test]
async fn duplicate_with_different_result_conflicts() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    world.recorded(world.evidence(EvidenceKind::Tests)).await;
    let mut changed = world.evidence(EvidenceKind::Tests);
    changed.result = json!({"suite":"dotnet-test","passed":4,"failed":0,"skipped":0});
    assert!(matches!(
        world.record(changed).await,
        Err(EvidenceError::Conflict)
    ));
    assert_eq!(world.count("release_evidence").await, 2);
    let audit: Value = sqlx::query_scalar(
        "SELECT payload FROM olympus.audit_event WHERE event_name = 'release.evidence.rejected'",
    )
    .fetch_one(&world.db.admin)
    .await
    .expect("rejection is audited");
    assert_eq!(
        audit,
        json!({"schema_version":1,"reason":"evidence_conflict","target":TARGET,"kind":"tests"})
    );
}

#[tokio::test]
async fn same_digest_for_other_run_conflicts() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    let task = insert_task(&world.db, world.project, "OTHER-1", "Other task").await;
    let other = RunId(new_id());
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) SELECT $1,project_id,$2,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at FROM olympus.run WHERE id = $3")
        .bind(other.as_uuid())
        .bind(task.id.as_uuid())
        .bind(world.run.as_uuid())
        .execute(&world.db.admin)
        .await
        .expect("second run");
    let mut evidence = world.evidence(EvidenceKind::Build);
    evidence.run = other;
    evidence.producer.run_id = "43".into();
    assert!(matches!(
        world.record(evidence).await,
        Err(EvidenceError::Conflict)
    ));
    assert_eq!(world.count("release_evidence").await, 1);
}

#[tokio::test]
async fn missing_smoke_is_not_qualified() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    world.recorded(world.evidence(EvidenceKind::Tests)).await;
    assert!(!world.record_pair().await);
    let view = world.view().await;
    assert_eq!(view["state"], "collecting");
    assert_eq!(view["verification_revision"], Value::Null);
    assert_eq!(view["smoke"], Value::Null);
    assert_eq!(reasons(&view), json!(["missing_smoke"]));
}

#[tokio::test]
async fn missing_pair_is_not_qualified() {
    let world = world().await;
    world.producer_evidence().await;
    let view = world.view().await;
    assert_eq!(view["state"], "collecting");
    assert_eq!(view["verification_revision"], Value::Null);
    assert_eq!(view["implementation_commit_sha"], Value::Null);
    assert_eq!(view["qa_commit_sha"], Value::Null);
    assert_eq!(reasons(&view), json!(["missing_pair"]));
}

#[tokio::test]
async fn tests_without_build_is_candidate_not_found() {
    let world = world().await;
    for kind in [EvidenceKind::Tests, EvidenceKind::Smoke] {
        assert!(matches!(
            world.record(world.evidence(kind)).await,
            Err(EvidenceError::CandidateNotFound)
        ));
    }
    assert_eq!(world.count("release_candidate").await, 0);
    assert_eq!(world.count("release_evidence").await, 0);
}

#[tokio::test]
async fn pair_without_build_is_candidate_not_found() {
    let world = world().await;
    let pair = world.pair(world.verdict().await);
    let refused = world.port.record_pair_evidence(&orchestrator(), pair).await;
    assert!(matches!(refused, Err(EvidenceError::CandidateNotFound)));
    assert_eq!(world.count("release_evidence").await, 0);
}

#[tokio::test]
async fn evidence_for_other_digest_is_refused() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    for kind in [EvidenceKind::Tests, EvidenceKind::Smoke] {
        let mut evidence = world.evidence(kind);
        evidence.image_digest = digest('2');
        assert!(matches!(
            world.record(evidence).await,
            Err(EvidenceError::CandidateNotFound)
        ));
    }
    assert_eq!(world.count("release_evidence").await, 1);
}

#[tokio::test]
async fn tests_for_other_sha_is_refused() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    let mut evidence = world.evidence(EvidenceKind::Tests);
    evidence.source_sha = sha('b');
    assert!(matches!(
        world.record(evidence).await,
        Err(EvidenceError::SourceMismatch)
    ));
    assert_eq!(world.count("release_evidence").await, 1);
}

#[tokio::test]
async fn pair_for_other_merged_sha_is_refused() {
    let world = world().await;
    world.producer_evidence().await;
    let mut pair = world.pair(world.verdict().await);
    pair.merged_sha = sha('b');
    let refused = world.port.record_pair_evidence(&orchestrator(), pair).await;
    assert!(matches!(refused, Err(EvidenceError::SourceMismatch)));
    assert_eq!(world.count("release_evidence").await, 3);
}

#[tokio::test]
async fn smoke_that_ran_other_digest_fails() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    world.recorded(world.evidence(EvidenceKind::Tests)).await;
    let mut smoke = world.evidence(EvidenceKind::Smoke);
    smoke.result = result_of(EvidenceKind::Smoke, &digest('2'));
    world.recorded(smoke).await;
    assert!(!world.record_pair().await);
    let view = world.view().await;
    assert_eq!(reasons(&view), json!(["smoke_failed"]));
    assert_eq!(view["smoke"]["image_digest"], digest('2'));
    assert_eq!(view["state"], "collecting");
}

#[tokio::test]
async fn unrelated_successful_tests_run_does_not_qualify() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    let mut unrelated = world.evidence(EvidenceKind::Tests);
    unrelated.producer.run_id = "99".into();
    world.recorded(unrelated).await;
    world.recorded(world.evidence(EvidenceKind::Smoke)).await;
    assert!(!world.record_pair().await);
    let view = world.view().await;
    assert_eq!(reasons(&view), json!(["producer_run_mismatch"]));
    assert_eq!(view["state"], "collecting");
    assert_eq!(view["verification_revision"], Value::Null);
}

#[tokio::test]
async fn evidence_older_than_24h_is_stale() {
    let world = world().await;
    world.complete().await;
    world.clock.set(start() + Duration::seconds(86_400));
    assert_eq!(world.view().await["verdict"]["qualified"], true);
    world.clock.set(start() + Duration::seconds(86_401));
    let view = world.view().await;
    assert_eq!(view["verdict"]["qualified"], false);
    assert_eq!(reasons(&view), json!(["stale_evidence"]));
}

#[tokio::test]
async fn future_observed_at_is_invalid() {
    let world = world().await;
    let mut ahead = world.evidence(EvidenceKind::Build);
    ahead.observed_at = start() + Duration::seconds(301);
    assert!(matches!(
        world.record(ahead).await,
        Err(EvidenceError::InvalidResult)
    ));
    assert_eq!(world.count("release_candidate").await, 0);
    let mut within = world.evidence(EvidenceKind::Build);
    within.observed_at = start() + Duration::seconds(300);
    world.recorded(within).await;
}

#[tokio::test]
async fn failed_new_attempt_clears_completion() {
    let world = world().await;
    world.complete().await;
    let mut retry = world.evidence(EvidenceKind::Tests);
    retry.producer.run_attempt = 2;
    retry.result = json!({"suite":"dotnet-test","passed":2,"failed":1,"skipped":0});
    assert!(!world.recorded(retry).await);
    let view = world.view().await;
    assert_eq!(view["state"], "collecting");
    assert_eq!(view["verification_revision"], Value::Null);
    assert_eq!(reasons(&view), json!(["tests_failed"]));
    assert_eq!(view["tests"]["status"], "failed");
}

#[tokio::test]
async fn newer_build_supersedes_older_candidate() {
    let world = world().await;
    world.complete().await;
    world.clock.advance(Duration::seconds(60));
    let mut newer = world.evidence(EvidenceKind::Build);
    newer.image_digest = digest('2');
    newer.producer.run_id = "43".into();
    world.recorded(newer).await;

    let views = world.views().await;
    assert_eq!(views.len(), 2);
    assert_eq!(views[0]["image_digest"], digest('2'));
    assert_eq!(views[0]["state"], "collecting");
    assert_eq!(views[1]["state"], "superseded");
    assert_eq!(views[1]["verification_revision"], Value::Null);
    assert_eq!(reasons(&views[1]), json!(["superseded"]));
    assert_eq!(world.view().await["image_digest"], digest('2'));
    assert!(
        world
            .history()
            .await
            .contains(&"release.candidate.superseded".to_owned())
    );

    let mut late = world.evidence(EvidenceKind::Tests);
    late.producer.run_attempt = 2;
    assert!(!world.recorded(late).await);
    assert_eq!(world.views().await[1]["state"], "superseded");
}

#[tokio::test]
async fn changed_base_digest_makes_candidate_ineligible() {
    let world = world().await;
    world.complete().await;
    sqlx::query("UPDATE olympus.release_target SET base_digest = $1 WHERE project_id = $2")
        .bind(digest('9'))
        .bind(world.project.as_uuid())
        .execute(&world.db.admin)
        .await
        .expect("change the target");
    let view = world.view().await;
    assert_eq!(view["verdict"]["qualified"], false);
    assert_eq!(reasons(&view), json!(["target_changed"]));

    let mut retry = world.evidence(EvidenceKind::Smoke);
    retry.producer.run_attempt = 2;
    assert!(!world.recorded(retry).await);
    let view = world.view().await;
    assert_eq!(view["state"], "collecting");
    assert_eq!(view["verification_revision"], Value::Null);
}

fn target_values() -> Value {
    json!({"target_id":"staging-check","namespace":"apps-production","deployment":"constant-learning",
        "image_repo":REPO,"public_host":"constant-learning.devoverflow.org",
        "source_repository":"HeliosPersonal/constant-learning","source_workflow":WORKFLOW,
        "deploy_repository":"HeliosPersonal/infrastructure-helios",
        "deploy_workflow":".github/workflows/olympus-deploy.yml","base_digest":null})
}

fn target(values: Value) -> NewReleaseTarget {
    serde_json::from_value(values).expect("target")
}

#[tokio::test]
async fn register_release_target_is_idempotent() {
    let world = world().await;
    let slug: String = sqlx::query_scalar("SELECT slug FROM olympus.project WHERE id = $1")
        .bind(world.project.as_uuid())
        .fetch_one(&world.db.admin)
        .await
        .expect("slug");
    let admin = Actor::Machine("olympus-admin".into());
    let register = |actor: Actor, slug: String, values: Value| {
        let port = &world.port;
        async move {
            port.register_release_target(&actor, &slug, target(values))
                .await
        }
    };

    let first = register(admin.clone(), slug.clone(), target_values()).await;
    assert!(matches!(first, Ok((p, true)) if p == world.project));
    let second = register(admin.clone(), slug.clone(), target_values()).await;
    assert!(matches!(second, Ok((p, false)) if p == world.project));

    let mut different = target_values();
    different["namespace"] = json!("other");
    let refused = register(admin.clone(), slug.clone(), different).await;
    assert!(matches!(refused, Err(EvidenceError::Conflict)));

    let observer = Actor::Observer(MemberId(new_id()));
    let refused = register(observer, slug.clone(), target_values()).await;
    assert!(matches!(refused, Err(EvidenceError::Forbidden)));

    let refused = register(admin.clone(), "no-such-project".into(), target_values()).await;
    assert!(matches!(refused, Err(EvidenceError::UnknownProject)));

    for (key, value) in [
        ("target_id", json!("Bad Target")),
        ("namespace", json!("")),
        ("public_host", json!("h".repeat(201))),
        ("base_digest", json!("sha256:12")),
    ] {
        let mut invalid = target_values();
        invalid[key] = value;
        let refused = register(admin.clone(), slug.clone(), invalid).await;
        assert!(
            matches!(refused, Err(EvidenceError::InvalidTarget)),
            "{key}"
        );
    }
    // The seeded target and the one registered here.
    assert_eq!(world.count("release_target").await, 2);
    let audits: Vec<Value> = sqlx::query_scalar(
        "SELECT payload FROM olympus.audit_event WHERE event_name = 'release.target.registered'",
    )
    .fetch_all(&world.db.admin)
    .await
    .expect("audit");
    assert_eq!(
        audits,
        [json!({"schema_version":1,"target_id":"staging-check"})]
    );
}

#[tokio::test]
async fn release_evidence_is_append_only() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    for statement in [
        "UPDATE olympus.release_evidence SET status = 'failed'",
        "DELETE FROM olympus.release_evidence",
    ] {
        let error = sqlx::query(statement)
            .execute(&world.db.app)
            .await
            .expect_err(statement);
        let code = error
            .as_database_error()
            .and_then(|e| e.code())
            .expect("database error");
        assert_eq!(code, "42501", "{statement}");
    }
}

#[tokio::test]
async fn unqualified_candidate_reads_as_collecting_without_revision() {
    let stale = world().await;
    stale.complete().await;
    stale.clock.set(start() + Duration::seconds(86_401));

    let changed = world().await;
    changed.complete().await;
    sqlx::query("UPDATE olympus.release_target SET base_digest = $1 WHERE project_id = $2")
        .bind(digest('9'))
        .bind(changed.project.as_uuid())
        .execute(&changed.db.admin)
        .await
        .expect("change the target");

    for (world, reason) in [(&stale, "stale_evidence"), (&changed, "target_changed")] {
        for view in [world.view().await, world.views().await.remove(0)] {
            assert_eq!(reasons(&view), json!([reason]));
            assert_eq!(view["state"], "collecting", "{reason}");
            assert_eq!(view["verification_revision"], Value::Null, "{reason}");
        }
    }
}

#[tokio::test]
async fn superseded_candidate_stays_superseded_when_stale() {
    let world = world().await;
    world.complete().await;
    world.clock.advance(Duration::seconds(60));
    let mut newer = world.evidence(EvidenceKind::Build);
    newer.image_digest = digest('2');
    newer.producer.run_id = "43".into();
    world.recorded(newer).await;
    world.clock.set(start() + Duration::seconds(90_000));

    let older = world.views().await.remove(1);
    assert_eq!(older["state"], "superseded");
    assert_eq!(older["verification_revision"], Value::Null);
}

#[tokio::test]
async fn producer_on_other_ref_is_not_trusted() {
    let world = world().await;
    let mut evidence = world.evidence(EvidenceKind::Build);
    evidence.producer.git_ref = "refs/heads/dev".into();
    assert!(matches!(
        world.record(evidence).await,
        Err(EvidenceError::ProducerNotTrusted)
    ));
    assert_eq!(world.count("release_candidate").await, 0);
    assert_eq!(world.count("release_evidence").await, 0);
}

#[tokio::test]
async fn pair_of_verdict_from_other_run_of_project_is_refused() {
    let world = world().await;
    world.producer_evidence().await;
    let task = insert_task(&world.db, world.project, "OTHER-1", "Other task").await;
    let other = RunId(new_id());
    sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) SELECT $1,project_id,$2,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at FROM olympus.run WHERE id = $3")
        .bind(other.as_uuid())
        .bind(task.id.as_uuid())
        .bind(world.run.as_uuid())
        .execute(&world.db.admin)
        .await
        .expect("second run");
    let verdict = seed_passed_verdict(
        &world.db,
        world.project,
        other,
        &sha('c'),
        &sha('d'),
        &sha('e'),
    )
    .await;
    let refused = world
        .port
        .record_pair_evidence(&orchestrator(), world.pair(verdict))
        .await;
    assert!(matches!(refused, Err(EvidenceError::VerdictNotPassed)));
    assert_eq!(world.count("release_evidence").await, 3);
}

#[tokio::test]
async fn smoke_from_other_producer_run_alone_does_not_qualify() {
    let world = world().await;
    world.recorded(world.evidence(EvidenceKind::Build)).await;
    world.recorded(world.evidence(EvidenceKind::Tests)).await;
    let mut unrelated = world.evidence(EvidenceKind::Smoke);
    unrelated.producer.run_id = "99".into();
    world.recorded(unrelated).await;
    assert!(!world.record_pair().await);
    let view = world.view().await;
    assert_eq!(reasons(&view), json!(["producer_run_mismatch"]));
    assert_eq!(view["state"], "collecting");
}
