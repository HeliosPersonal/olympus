//! Composition, role ownership, the bound inputs, findings and outcomes.

use std::time::Duration;

use futures::StreamExt;
use olympus_app::{
    artifacts::{ArtifactCatalog, store::ArtifactStore},
    tools::CallEnd,
    verification::{CurrentVerdictError, VerdictReader, VerifyError, ports::CheckRunnerError},
};
use olympus_domain::{
    evidence::{
        ExitKind, ReportError, VerdictOutcome, VerdictRow, VerdictStatus, composition_message,
    },
    ids::RunId,
    tools::OperationRole,
    workflow::{roles::Role, scope::ScopeViolation},
};
use serde_json::{Value, json};
use uuid::Uuid;

use super::support::{
    COMMANDS, DEVELOPER_FILE, Paired, QA_FILE, REPO, RUNNER, actor, git, passing_report, reference,
    report_ending, same, unavailable,
};

const EXISTING: &str = "tests/acceptance/existing.rs";

/// The refs that verification must leave alone, and the state of both role worktrees.
fn untouched(paired: &Paired) -> Vec<String> {
    let mut state = vec![paired.mirror_git(&[
        "for-each-ref",
        "--format=%(refname) %(objectname)",
        "refs/heads/",
        "refs/remotes/",
    ])];
    for role in [OperationRole::Developer, OperationRole::Qa] {
        let dir = &paired.world.tree(role).path;
        state.push(git(dir, &["rev-parse", "HEAD"]));
        state.push(git(dir, &["status", "--porcelain"]));
    }
    state
}

#[tokio::test]
async fn matched_pair_composes_and_passes() {
    let paired = Paired::new().await;
    let world = &paired.world;
    let (developer, qa) = paired.both_work().await;
    let before = untouched(&paired);

    let verdict = paired.passed().await;

    assert_eq!(verdict.outcome, VerdictOutcome::Pass);
    assert_eq!(verdict.developer_sha, developer);
    assert_eq!(verdict.qa_sha, qa);
    assert_eq!(verdict.parent_composed_sha, None);
    let composed = &verdict.composed_commit_sha;
    assert_eq!(
        paired.mirror_git(&["log", "-1", "--format=%P", composed]),
        format!("{developer} {qa}")
    );
    assert_eq!(
        paired.mirror_git(&["log", "-1", "--format=%B", composed]),
        composition_message(verdict.run_id, 1, &developer, &qa).trim_end()
    );
    assert_eq!(
        paired.mirror_git(&["rev-parse", &format!("{composed}^{{tree}}")]),
        verdict.composed_tree_sha
    );
    assert_eq!(&paired.pinned(&verdict), composed);
    let files = paired.mirror_git(&["ls-tree", "-r", "--name-only", composed]);
    for path in [DEVELOPER_FILE.0, QA_FILE.0] {
        assert!(files.lines().any(|line| line == path), "{path} is missing");
    }
    assert_eq!(
        untouched(&paired),
        before,
        "a role branch or worktree moved"
    );

    let seen = paired.runner.seen();
    assert_eq!(seen.len(), 1);
    let request = &seen[0];
    assert_eq!(&request.commit_sha, composed);
    assert_eq!(request.tree_sha, verdict.composed_tree_sha);
    assert_eq!(request.commands, COMMANDS);
    assert_eq!(request.slug, world.slug);
    assert_eq!(request.mirror_dir, world.mirror_dir());
    assert_eq!(
        (
            request.project_id,
            request.run_id,
            request.step_id,
            request.attempt_id
        ),
        (
            world.integration.project_id,
            world.integration.run_id,
            world.integration.step_id,
            world.integration.attempt_id
        )
    );

    // The reader that the later cards build needs no runner.
    let reader = VerdictReader::new(
        paired.ledger.clone(),
        paired.roles(),
        paired.composition.clone(),
    );
    let current = reader
        .current_passing_verdict(world.project(), verdict.run_id)
        .await
        .expect("the current verdict");
    assert_eq!(current, verdict);
}

#[tokio::test]
async fn qa_ownership_preserved() {
    let paired = Paired::new().await;
    let (_, qa) = paired.both_work().await;

    let verdict = paired.passed().await;

    let expected = paired.ls_tree(&paired.mirror(), &qa);
    assert_eq!(expected.len(), 2, "the existing and the new check");
    assert_eq!(verdict.qa_check_manifest, expected);
    assert_eq!(
        verdict.qa_check_manifest,
        paired.ls_tree(&paired.mirror(), &verdict.composed_commit_sha)
    );
}

#[tokio::test]
async fn developer_tampering_is_blocked() {
    let paired = Paired::new().await;
    paired.world.work(OperationRole::Qa, &[QA_FILE]).await;
    let head = paired.world.commit(
        OperationRole::Developer,
        &[DEVELOPER_FILE, (EXISTING, "#[test]\nfn weakened() {}\n")],
    );
    paired.insert_head(Role::Developer, &head).await;
    let violation = ScopeViolation::DeveloperTouchedQaPath(EXISTING.to_owned());

    for _ in 0..2 {
        let refused = paired.verify().await;
        let Err(VerifyError::ScopeViolation(role, violations)) = refused else {
            panic!("not a scope violation: {refused:?}");
        };
        assert_eq!(role, Role::Developer);
        assert_eq!(violations, vec![violation.clone()]);
    }

    assert_eq!(
        paired.finding_details().await,
        vec![(
            "scope_violation".to_owned(),
            json!({
                "role": "developer",
                "responsible": "developer",
                "violations": [violation.to_string()]
            })
        )]
    );
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.runner.runs(), 0);
}

#[tokio::test]
async fn composed_qa_difference_is_tampering() {
    let paired = Paired::new().await;
    let (_, qa) = paired.both_work().await;
    paired.composition.tamper_composed(&qa);
    // The first QA entry by path is the altered one.
    let path = "tests/acceptance/existing.rs";

    let refused = paired.verify().await;

    let Err(VerifyError::QaTampering(paths)) = refused else {
        panic!("not tampering: {refused:?}");
    };
    assert_eq!(paths, vec![path.to_owned()]);
    assert_eq!(
        paired.finding_details().await,
        vec![(
            "qa_tampering".to_owned(),
            json!({"paths": [path], "responsible": "developer"})
        )]
    );
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.runner.runs(), 0);
}

#[tokio::test]
async fn verdict_binds_all_inputs() {
    const SECRET: &str = "fixture-secret-value-7f3a";
    let paired = Paired::new().await;
    let world = &paired.world;
    world.registry.register("fixture", SECRET);
    let mut report = passing_report();
    report.results[0].stdout_tail = format!("before {SECRET} \0 after");
    report.results[0].stderr_tail = format!("{}{}", "a".repeat(1000), "x".repeat(4096));
    report.results[1].skipped_tests = vec![format!("skipped_{SECRET}")];
    paired.runner.answer(Ok(report));
    let (developer, qa) = paired.both_work().await;

    let row = paired.passed().await;
    println!("verdict row: {row:?}");

    let claim = &world.integration;
    assert_eq!(row.project_id, claim.project_id);
    assert_eq!(row.run_id, claim.run_id);
    assert_eq!(row.step_id, claim.step_id);
    assert_eq!(row.attempt_id, claim.attempt_id);
    assert_eq!(row.task_id.as_uuid(), paired.task_id);
    assert_eq!(row.analyst_brief_id, paired.brief.id);
    assert_eq!(row.brief_revision, 1);
    assert_eq!(row.base_sha, world.main);
    assert_eq!((&row.developer_sha, &row.qa_sha), (&developer, &qa));
    assert_eq!(row.runner_environment, RUNNER);
    assert_eq!(
        row.checks[0].stdout_tail,
        "before [REDACTED:fixture] \u{FFFD} after"
    );
    assert_eq!(row.checks[0].stderr_tail, "x".repeat(4096));
    assert_eq!(
        row.checks[1].skipped_tests,
        vec!["skipped_[REDACTED:fixture]".to_owned()]
    );

    let (view, key) = paired
        .catalog
        .find(row.project_id, row.evidence_artifact_id)
        .await
        .expect("find the artifact")
        .expect("an artifact");
    assert_eq!(
        view.name,
        format!("verification-{}.json", &row.composed_commit_sha[..12])
    );
    assert_eq!(view.media_type, "application/vnd.olympus.evidence+json");
    assert_eq!(
        (view.run_id, view.step_id, view.attempt_id),
        (claim.run_id, Some(claim.step_id), Some(claim.attempt_id))
    );
    olympus_app::artifacts::verify(
        paired.catalog.as_ref(),
        paired.store.as_ref(),
        row.project_id,
        row.evidence_artifact_id,
    )
    .await
    .expect("the artifact verifies");
    let mut object = paired.store.get(&key).await.expect("open the artifact");
    let mut bytes = Vec::new();
    while let Some(chunk) = object.stream.next().await {
        bytes.extend_from_slice(&chunk.expect("read a chunk"));
    }
    assert!(!String::from_utf8_lossy(&bytes).contains(SECRET));
    let document: Value = serde_json::from_slice(&bytes).expect("evidence JSON");
    assert_eq!(
        document,
        json!({
            "schema_version": 1,
            "run_id": row.run_id,
            "task_id": row.task_id,
            "analyst_brief_id": row.analyst_brief_id,
            "brief_revision": 1,
            "base_sha": row.base_sha,
            "developer_sha": developer,
            "qa_sha": qa,
            "composed_commit_sha": row.composed_commit_sha,
            "composed_tree_sha": row.composed_tree_sha,
            "environment": RUNNER,
            "checks": row.checks,
            "qa_check_manifest": row.qa_check_manifest
        })
    );
    assert_eq!(
        document["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .map(|check| check["command"].clone())
            .collect::<Vec<_>>(),
        COMMANDS
    );

    let (checks, digest): (String, Vec<u8>) = sqlx::query_as(
        "SELECT checks::text, evidence_sha256 FROM olympus.verification_verdict WHERE id = $1",
    )
    .bind(row.id)
    .fetch_one(&world.db.admin)
    .await
    .expect("read the row");
    assert!(!checks.contains(SECRET));
    assert_eq!(
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        view.sha256
    );

    let history = world.history("evidence.verdict.recorded").await;
    assert_eq!(history.len(), 1);
    assert_eq!(
        history[0].1,
        json!({
            "schema_version": 1,
            "verdict_id": row.id,
            "outcome": "pass",
            "developer_sha": developer,
            "qa_sha": qa,
            "composed_commit_sha": row.composed_commit_sha,
            "composed_tree_sha": row.composed_tree_sha
        })
    );
}

#[tokio::test]
async fn mixed_pairs_are_rejected() {
    let paired = Paired::new().await;
    let world = &paired.world;
    let (developer, _) = paired.both_work().await;
    let service = paired.service();

    let mut elsewhere = world.integration.clone();
    elsewhere.project_id = world.foreign.project_id;
    let refused = service.verify_pair(&actor(), &elsewhere).await;
    assert!(
        matches!(refused, Err(VerifyError::RunNotFound)),
        "{refused:?}"
    );

    paired.insert_head(Role::Developer, &"f".repeat(40)).await;
    let refused = paired.verify().await;
    assert!(
        matches!(refused, Err(VerifyError::UnknownCommit(Role::Developer))),
        "{refused:?}"
    );

    let tree = paired.mirror_git(&["rev-parse", &format!("{developer}^{{tree}}")]);
    let orphan = git(&paired.mirror(), &["commit-tree", &tree, "-m", "no parent"]);
    paired.insert_head(Role::Developer, &orphan).await;
    let refused = paired.verify().await;
    assert!(
        matches!(refused, Err(VerifyError::NotDescendant(Role::Developer))),
        "{refused:?}"
    );

    sqlx::query("UPDATE olympus.run SET source_revision = $1 WHERE id = $2")
        .bind("b".repeat(40))
        .bind(world.integration.run_id.as_uuid())
        .execute(&world.db.admin)
        .await
        .expect("move the source revision");
    let refused = paired.verify().await;
    assert!(
        matches!(refused, Err(VerifyError::BaseMismatch(Role::Developer))),
        "{refused:?}"
    );

    // At most one finding per attempt and kind: the first of the three stays.
    assert_eq!(
        paired.finding_details().await,
        vec![(
            "unverifiable_head".to_owned(),
            json!({"role": "developer", "reason": "unknown_commit"})
        )]
    );
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.runner.runs(), 0);
}

#[tokio::test]
async fn missing_contribution_is_a_finding() {
    let paired = Paired::new().await;
    let world = &paired.world;
    let service = paired.service();
    let missing = |role: &str| {
        (
            "missing_contribution".to_owned(),
            json!({"role": role, "responsible": role}),
        )
    };

    // No work at all: the developer is named first. A repeated call adds nothing.
    for _ in 0..2 {
        let refused = paired.verify().await;
        assert!(
            matches!(
                refused,
                Err(VerifyError::MissingContribution(Role::Developer))
            ),
            "{refused:?}"
        );
    }
    assert_eq!(paired.finding_details().await, vec![missing("developer")]);

    let developer = OperationRole::Developer;
    world.work(developer, &[DEVELOPER_FILE]).await;
    let second = paired.next_attempt(&world.integration).await;
    let refused = service.verify_pair(&actor(), &second).await;
    assert!(
        matches!(refused, Err(VerifyError::MissingContribution(Role::Qa))),
        "{refused:?}"
    );
    assert_eq!(
        paired.finding_details().await,
        vec![missing("developer"), missing("qa")]
    );

    // A head whose tree is the base tree again.
    world.work(OperationRole::Qa, &[QA_FILE]).await;
    let dir = &world.tree(developer).path;
    git(dir, &["rm", "--quiet", DEVELOPER_FILE.0]);
    git(dir, &["commit", "--quiet", "--message", "revert"]);
    world.record(developer).await;
    let third = paired.next_attempt(&second).await;
    let refused = service.verify_pair(&actor(), &third).await;
    assert!(
        matches!(
            refused,
            Err(VerifyError::MissingContribution(Role::Developer))
        ),
        "{refused:?}"
    );
    assert_eq!(
        paired.finding_details().await,
        vec![missing("developer"), missing("qa"), missing("developer")]
    );
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.runner.runs(), 0);
}

#[tokio::test]
async fn merge_conflict_is_a_finding() {
    let paired = Paired::new().await;
    paired.both_work().await;
    // 150 paths, the first of 600 characters.
    let mut paths = vec!["a".repeat(600)];
    paths.extend((0..149).map(|n| format!("p{n:03}")));
    paired.composition.conflict_on(paths);

    let refused = paired.verify().await;

    assert!(
        matches!(refused, Err(VerifyError::MergeConflict(_))),
        "{refused:?}"
    );
    let mut listed = vec!["a".repeat(500)];
    listed.extend((0..99).map(|n| format!("p{n:03}")));
    let findings = paired.findings(paired.world.integration.run_id).await;
    assert_eq!(findings.len(), 1);
    let finding = &findings[0];
    assert_eq!(finding.kind, "merge_conflict");
    assert_eq!(finding.severity, "blocking");
    assert_eq!(finding.summary, "paired verification blocked");
    assert_eq!(finding.detail, json!({"paths": listed}));
    assert_eq!(finding.step_id, paired.world.integration.step_id.as_uuid());
    assert_eq!(
        finding.attempt_id,
        paired.world.integration.attempt_id.as_uuid()
    );
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.runner.runs(), 0);
}

#[tokio::test]
async fn failing_check_is_recorded() {
    let paired = Paired::new().await;
    paired.both_work().await;
    paired
        .runner
        .answer(Ok(report_ending(ExitKind::TestFailed, 101)));

    let row = paired.passed().await;

    assert_eq!(row.outcome, VerdictOutcome::Fail);
    assert_eq!(row.checks[1].exit_kind, ExitKind::TestFailed);
    assert_eq!(row.checks[1].exit_code, Some(101));
    assert_eq!(paired.passed().await, row, "a fail verdict is reused");
    assert_eq!(paired.runner.runs(), 1);
    assert_eq!(paired.rows().await, 1);
    assert_eq!(paired.finding_details().await, Vec::new());
}

#[tokio::test]
async fn environment_verdict_is_retried() {
    let paired = Paired::new().await;
    paired.both_work().await;
    paired
        .runner
        .answer(Ok(report_ending(ExitKind::InfraError, 1)));

    let broken = paired.passed().await;
    assert_eq!(broken.outcome, VerdictOutcome::Environment);
    let current = paired
        .service()
        .reader()
        .current_passing_verdict(broken.project_id, broken.run_id)
        .await;
    assert!(
        matches!(&current, Err(CurrentVerdictError::Failed(row)) if same(row, &broken)),
        "{current:?}"
    );

    let passed = paired.passed().await;
    assert_eq!(passed.outcome, VerdictOutcome::Pass);
    assert_eq!(
        passed.parent_composed_sha.as_deref(),
        Some(broken.composed_commit_sha.as_str())
    );
    assert_eq!(paired.passed().await, passed, "the pass is found first");
    assert_eq!(paired.runner.runs(), 2);
    assert_eq!(paired.rows().await, 2);
}

#[tokio::test]
async fn bad_report_stores_nothing() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let mut report = passing_report();
    report.results.pop();
    paired.runner.answer(Ok(report));

    let refused = paired.verify().await;

    assert!(
        matches!(
            refused,
            Err(VerifyError::BadReport(ReportError::CommandMismatch))
        ),
        "{refused:?}"
    );
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.finding_details().await, Vec::new());
}

#[tokio::test]
async fn runner_failure_stores_nothing() {
    let paired = Paired::new().await;
    paired.both_work().await;

    paired.runner.answer(Err(unavailable()));
    let refused = paired.verify().await;
    assert!(
        matches!(
            refused,
            Err(VerifyError::Runner(CheckRunnerError::Unavailable(_)))
        ),
        "{refused:?}"
    );

    // The gate is never released, so only the check limit ends the run.
    let _gate = paired.runner.block();
    let refused = paired
        .service()
        .with_check_limit(Duration::from_millis(50))
        .verify_pair(&actor(), &paired.world.integration)
        .await;
    assert!(
        matches!(
            refused,
            Err(VerifyError::Runner(CheckRunnerError::TimedOut))
        ),
        "{refused:?}"
    );

    assert_eq!(paired.runner.runs(), 2);
    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.finding_details().await, Vec::new());
}

#[tokio::test]
async fn tool_ack_cannot_substitute() {
    let paired = Paired::new().await;
    let world = &paired.world;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[DEVELOPER_FILE]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "push", &head).await;
    let run: RunId = world.integration.run_id;

    let current = paired
        .service()
        .reader()
        .current_passing_verdict(world.project(), run)
        .await;

    assert!(
        matches!(current, Err(CurrentVerdictError::None)),
        "{current:?}"
    );
}

#[tokio::test]
async fn verdict_rows_are_immutable() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let row = paired.passed().await;
    let app = &paired.world.db.app;

    for sql in [
        "UPDATE olympus.verification_verdict SET outcome = 'fail' WHERE id = $1",
        "DELETE FROM olympus.verification_verdict WHERE id = $1",
    ] {
        let as_app = sqlx::query(sql).bind(row.id).execute(app).await;
        assert!(as_app.is_err(), "olympus_app: {sql}");
        let as_admin = sqlx::query(sql)
            .bind(row.id)
            .execute(&paired.world.db.admin)
            .await;
        assert!(as_admin.is_err(), "the trigger: {sql}");
    }

    let second_child = sqlx::query(
        "INSERT INTO olympus.verification_verdict (id, project_id, run_id, step_id, \
         attempt_id, task_id, analyst_brief_id, brief_revision, base_sha, developer_sha, \
         qa_sha, parent_composed_sha, composed_commit_sha, composed_tree_sha, outcome, \
         runner_environment, checks, qa_check_manifest, evidence_artifact_id, \
         evidence_sha256, created_by, created_at) \
         SELECT $1, project_id, run_id, step_id, attempt_id, task_id, analyst_brief_id, \
         brief_revision, base_sha, developer_sha, qa_sha, parent_composed_sha, $2, \
         composed_tree_sha, 'environment', runner_environment, checks, qa_check_manifest, \
         evidence_artifact_id, evidence_sha256, created_by, created_at \
         FROM olympus.verification_verdict WHERE id = $3",
    )
    .bind(Uuid::now_v7())
    .bind("b".repeat(40))
    .bind(row.id)
    .execute(&paired.world.db.admin)
    .await;
    let error = second_child.expect_err("a second child of the same parent");
    let constraint = error
        .as_database_error()
        .and_then(|error| error.constraint())
        .expect("a constraint violation");
    assert!(constraint.contains("parent_composed_sha"), "{constraint}");
    assert_eq!(paired.rows().await, 1);
    assert_eq!(
        paired.pinned(&row),
        paired.mirror_git(&[
            "rev-parse",
            &reference(row.run_id, &row.composed_commit_sha)
        ])
    );
}

/// `first` works, the other role builds on that commit, and the pair goes through
/// verification and publication with both contributions.
async fn shared_history_keeps_both(first: Role) {
    let paired = Paired::new().await;
    let world = &paired.world;
    let (developer, qa) = paired.work_on_top_of(first).await;

    let verdict = paired.passed().await;

    assert_eq!(verdict.outcome, VerdictOutcome::Pass);
    assert_eq!((&verdict.developer_sha, &verdict.qa_sha), (&developer, &qa));
    assert_eq!(verdict.base_sha, world.main);
    paired.assert_both_contributions(&verdict);
    assert_eq!(
        verdict.qa_check_manifest,
        paired.ls_tree(&paired.mirror(), &qa)
    );
    assert_eq!(paired.runner.seen()[0].tree_sha, verdict.composed_tree_sha);

    let service = paired.service();
    let status = service.reader().status(&verdict).await.expect("status");
    assert_eq!(status, VerdictStatus::Current);
    let current = service
        .reader()
        .current_passing_verdict(verdict.project_id, verdict.run_id)
        .await
        .expect("current");
    assert_eq!(current, verdict);

    service
        .publish(&actor(), &world.integration, verdict.id, REPO)
        .await
        .expect("publish");
    let end = world.execute().await;
    assert!(matches!(end, CallEnd::Succeeded { .. }), "{end:?}");
    assert_eq!(
        world
            .github
            .branch_tip(REPO, &world.branch(OperationRole::Integration)),
        Some(verdict.composed_commit_sha)
    );
}

#[tokio::test]
async fn qa_history_with_developer_work_drops_nothing() {
    shared_history_keeps_both(Role::Developer).await;
}

#[tokio::test]
async fn developer_history_with_qa_checks_drops_nothing() {
    shared_history_keeps_both(Role::Qa).await;
}

/// Removes a composed commit and its verify ref, as a mirror that was made again lacks them.
fn lose_composed(paired: &Paired, verdict: &VerdictRow) {
    let sha = &verdict.composed_commit_sha;
    paired.mirror_git(&["update-ref", "-d", &reference(verdict.run_id, sha)]);
    let object = paired
        .mirror()
        .join("objects")
        .join(&sha[..2])
        .join(&sha[2..]);
    std::fs::remove_file(object).expect("remove the composed commit");
}

/// New work of the developer after a first verdict.
async fn more_work(paired: &Paired) -> String {
    paired
        .world
        .work(
            OperationRole::Developer,
            &[("src/more.rs", "pub fn more() {}\n")],
        )
        .await
}

#[tokio::test]
async fn lost_parent_is_left_out_of_the_composition() {
    let paired = Paired::new().await;
    let (_, qa) = paired.both_work().await;
    let first = paired.passed().await;
    let developer = more_work(&paired).await;
    lose_composed(&paired, &first);

    let second = paired.passed().await;

    assert_eq!(second.outcome, VerdictOutcome::Pass);
    assert_eq!(
        second.parent_composed_sha.as_ref(),
        Some(&first.composed_commit_sha)
    );
    assert_eq!(
        paired.mirror_git(&["log", "-1", "--format=%P", &second.composed_commit_sha]),
        format!("{developer} {qa}")
    );
}

#[tokio::test]
async fn lost_composed_commit_is_recomposed() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;
    lose_composed(&paired, &first);

    let again = paired.passed().await;

    assert!(same(&first, &again), "{again:?}");
    assert_eq!(paired.pinned(&first), first.composed_commit_sha);
    assert_eq!(paired.rows().await, 1);
}

#[tokio::test]
async fn unrecoverable_composed_commit_is_reported() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;
    more_work(&paired).await;
    let second = paired.passed().await;
    // Without its parent the second composition gives another commit.
    lose_composed(&paired, &first);
    lose_composed(&paired, &second);

    let lost = paired.verify().await;

    assert!(matches!(lost, Err(VerifyError::ComposedLost)), "{lost:?}");
}
