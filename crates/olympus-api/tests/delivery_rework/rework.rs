//! Paired verification, the two routing gates and the rework rounds against the real engine
//! (T8, pull request C). Each case counts the Jobs, because each Job is paid.

use futures::future::join_all;
use olympus_app::{
    delivery::{
        StepHandler,
        ports::{GateLedger, NewQaReview, ReviewError},
    },
    tasks::{TaskBoard, TaskError},
};
use olympus_domain::{
    evidence::ExitKind,
    ids::AttemptId,
    workflow::{roles::Role, step_result::StepResult},
};
use olympus_postgres::delivery::PgDeliveryLedger;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    flow::{RED, blamed, gate_failed, oracle, reports, transient},
    support::{COMMANDS, Delivery, Limits, Run, actor, blocked, within},
};

fn kinds_of(input: &Value) -> Vec<String> {
    let mut kinds: Vec<String> = input["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|found| found["kind"].as_str().expect("a kind").to_owned())
        .collect();
    kinds.sort();
    kinds
}

fn sorted(mut names: Vec<&str>) -> Vec<&str> {
    names.sort_unstable();
    names
}

/// The nodes that a rework of the implementation gate runs again.
fn implementation_round() -> Vec<&'static str> {
    sorted(vec![
        "developer",
        "join_dev_qa",
        "paired_verify",
        "oracle_review",
        "gate_implementation",
    ])
}

fn tests_round() -> Vec<&'static str> {
    sorted(vec![
        "qa",
        "join_dev_qa",
        "paired_verify",
        "oracle_review",
        "gate_implementation",
        "gate_tests",
    ])
}

#[tokio::test]
async fn implementation_failure_reworks_developer_only() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    delivery.runner.fail_next(ExitKind::TestFailed);
    delivery.cluster.script(
        Role::Oracle,
        oracle(
            vec![
                blamed("wrong_answer", "blocking", Some("developer")),
                blamed("qa_note", "warning", Some("qa")),
                blamed("general_note", "warning", None),
            ],
            None,
        ),
    );
    let gate = delivery.claim_step(run, "gate_implementation").await;
    let verdict = delivery.verdict(run).await;
    assert_eq!(verdict.outcome, "fail");
    let (jobs, mark) = (delivery.all_jobs(run), delivery.world.mark());

    let outcome = delivery.step_as_dispatched(&gate).await;

    assert_eq!(outcome.result, gate_failed("developer"));
    assert_eq!(delivery.all_jobs(run), jobs, "a gate starts no Job");
    delivery.world.assert_no_calls_since(mark, "a gate");
    let decisions = delivery.decisions(run).await;
    assert_eq!(decisions.len(), 1);
    assert_eq!(
        decisions[0].summary(),
        (
            "gate_implementation",
            "developer",
            Some("implementation"),
            "developer"
        )
    );
    assert_eq!(decisions[0].verdict_id, Some(verdict.id));
    assert_eq!(delivery.nodes_of(run, 1).await, implementation_round());

    let (_, outcome) = delivery.run_to(run, "developer").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    let input = delivery
        .findings_input(run, Role::Developer)
        .expect("findings.json after a rework");
    assert_eq!(input["schema_version"], 1);
    // Only what is for this role or for nobody.
    assert_eq!(kinds_of(&input), ["general_note", "wrong_answer"]);
    let checks = input["checks"].as_array().expect("checks");
    assert_eq!(checks.len(), 1, "{input}");
    assert_eq!(checks[0]["command"], json!(COMMANDS[1]));
    assert_eq!(input["ci"], Value::Null);
    let seen = delivery.cluster.seen(run.id, Role::Developer);
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].envelope.iteration, 1);
    assert_eq!(seen[1].envelope.inputs.len(), 3);

    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
    assert_eq!(outcome.result, StepResult::GatePassed);
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;
    assert_eq!(outcome.result, StepResult::GatePassed);

    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    assert_eq!(delivery.jobs(run, Role::Qa), 1);
    assert_eq!(delivery.jobs(run, Role::Oracle), 2);
    assert_eq!(delivery.all_jobs(run), 7);
    assert_eq!(delivery.runner.runs(), 2);
    let second: Vec<String> = delivery.nodes_of(run, 1).await;
    assert_eq!(second, implementation_round());
    delivery
        .print_evidence(run, "implementation_failure_reworks_developer_only")
        .await;
}

#[tokio::test]
async fn qa_correction_reworks_qa_only() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(
            vec![
                blamed("wrong_check", "blocking", Some("qa")),
                blamed("developer_note", "warning", Some("developer")),
                blamed("general_note", "warning", None),
            ],
            Some(true),
        ),
    );
    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
    assert_eq!(outcome.result, StepResult::GatePassed);
    let verdict = delivery.verdict(run).await;
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;

    assert_eq!(outcome.result, gate_failed("qa"));
    let decisions = delivery.decisions(run).await;
    let summaries: Vec<_> = decisions.iter().map(|found| found.summary()).collect();
    assert_eq!(
        summaries,
        [
            ("gate_implementation", "pass", Some("qa"), "pass"),
            ("gate_tests", "qa", Some("qa"), "qa"),
        ]
    );
    assert!(decisions[1].review_id.is_some());
    assert_eq!(decisions[1].verdict_id, Some(verdict.id));
    let reviews: i64 = delivery
        .world
        .count("SELECT count(*) FROM olympus.qa_check_review")
        .await;
    assert_eq!(reviews, 1);

    let (claim, outcome) = delivery.run_to(run, "qa").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert!(claim.iteration > 0);
    let input = delivery
        .findings_input(run, Role::Qa)
        .expect("findings.json");
    assert_eq!(kinds_of(&input), ["general_note", "wrong_check"]);
    let seen = delivery.cluster.seen(run.id, Role::Qa);
    assert_eq!(seen[1].envelope.resume_sha.as_ref(), Some(&verdict.qa_sha));

    let (_, outcome) = delivery.run_to(run, "gate_tests").await;
    assert_eq!(outcome.result, StepResult::GatePassed);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    assert_eq!(delivery.jobs(run, Role::Qa), 2);
    assert_eq!(delivery.all_jobs(run), 7);
    assert_eq!(delivery.nodes_of(run, claim.iteration).await, tests_round());
    delivery
        .print_evidence(run, "qa_correction_reworks_qa_only")
        .await;
}

#[tokio::test]
async fn qa_correction_needs_recorded_review() {
    let delivery = Delivery::new().await;
    let gates = PgDeliveryLedger::new(delivery.world.db.app.clone(), delivery.world.clock.clone());
    let wrong = || blamed("wrong_check", "blocking", Some("qa"));
    let review = |verdict_id, approved, rationale: &str| NewQaReview {
        verdict_id,
        approved,
        rationale: rationale.to_owned(),
    };

    let run = delivery.start_run().await;
    delivery
        .cluster
        .script(Role::Oracle, oracle(vec![wrong()], None));
    let developer = {
        let (developer, qa) = delivery.parallel(run).await;
        delivery.complete(&developer).await;
        delivery.complete(&qa).await;
        developer.attempt_id
    };
    let oracle_claim = delivery.claim_step(run, "oracle_review").await;
    delivery.complete(&oracle_claim).await;
    delivery.run_to(run, "gate_implementation").await;
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;

    assert_eq!(outcome.result, blocked("qa_review_missing"));
    let decisions = delivery.decisions(run).await;
    assert_eq!(
        decisions[1].summary(),
        (
            "gate_tests",
            "blocked_qa_review",
            Some("qa"),
            "qa_review_missing"
        )
    );
    assert_eq!(delivery.count_kind(run, "qa_review_missing").await, 1);
    assert_eq!(delivery.run_state(run).await.0, "blocked");
    delivery.assert_nothing_to_claim(run).await;

    let verdict = delivery.verdict(run).await.id;
    let attempt = oracle_claim.attempt_id;
    let good = "The check asked for the wrong answer.";
    let owner = actor();
    let record = |attempt: AttemptId, new| gates.record_qa_review(&owner, run.id, attempt, new);
    assert!(matches!(
        record(developer, review(verdict, true, good)).await,
        Err(ReviewError::NotOracle)
    ));
    assert!(matches!(
        record(attempt, review(Uuid::now_v7(), true, good)).await,
        Err(ReviewError::UnknownVerdict)
    ));
    assert!(matches!(
        record(attempt, review(verdict, true, "short")).await,
        Err(ReviewError::RationaleLength)
    ));
    let first = record(attempt, review(verdict, true, good))
        .await
        .expect("record the review");
    let again = record(attempt, review(verdict, false, good))
        .await
        .expect("a second call");
    assert_eq!((again.id, again.approved), (first.id, true));

    let jobs = delivery.all_jobs(run);
    delivery.rerun(run, "gate_tests").await;
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;
    assert_eq!(outcome.result, gate_failed("qa"));
    assert_eq!(delivery.all_jobs(run), jobs);
    let (claim, outcome) = delivery.run_to(run, "qa").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert!(claim.iteration > 0);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);

    // A review that does not approve blocks, also when the gate runs again.
    let run = delivery.start_run().await;
    delivery
        .cluster
        .script(Role::Oracle, oracle(vec![wrong()], Some(false)));
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;
    assert_eq!(outcome.result, blocked("qa_review_missing"));
    delivery.rerun(run, "gate_tests").await;
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;
    assert_eq!(outcome.result, blocked("qa_review_missing"));
    assert_eq!(delivery.all_jobs(run), 5);
}

#[tokio::test]
async fn rework_resumes_from_verified_head() {
    let delivery = Delivery::new().await;
    for (role, node, gate, review) in [
        (Role::Developer, "developer", "gate_implementation", None),
        (Role::Qa, "qa", "gate_tests", Some(true)),
    ] {
        let run = delivery.start_run().await;
        delivery.cluster.script(
            Role::Oracle,
            oracle(vec![blamed("wrong", "blocking", Some(node))], review),
        );
        delivery.run_to(run, gate).await;
        let verdict = delivery.verdict(run).await;
        let head = match role {
            Role::Developer => verdict.developer_sha,
            _ => verdict.qa_sha,
        };

        let (_, outcome) = delivery.run_to(run, node).await;

        // The fake Job checks out `resume_sha` from its bundle, so the bundle holds it.
        assert_eq!(outcome.result, StepResult::Succeeded, "{node}");
        let seen = delivery.cluster.seen(run.id, role);
        assert_eq!(seen.len(), 2, "{node}");
        assert_eq!(seen[1].envelope.resume_sha.as_ref(), Some(&head), "{node}");
        assert_eq!(delivery.heads(run, role).await.len(), 2, "{node}");
    }
}

#[tokio::test]
async fn budget_exhaustion_blocks() {
    const BUDGET_SECONDS: i64 = 14_400;
    let delivery = Delivery::new().await;
    let exhausted = async |run: Run, node: &str| {
        delivery.world.advance(BUDGET_SECONDS);
        let jobs = delivery.all_jobs(run);
        let mark = delivery.world.mark();
        let iterations = delivery.last_iteration(run).await;
        let claim = delivery.claim(run).await;
        assert_eq!(claim.node_key, node);

        let outcome = delivery.step_as_dispatched(&claim).await;

        assert_eq!(outcome.result, blocked("budget_exhausted"), "{node}");
        assert_eq!(delivery.all_jobs(run), jobs, "{node}");
        delivery.world.assert_no_calls_since(mark, node);
        assert_eq!(delivery.last_iteration(run).await, iterations, "{node}");
        assert_eq!(
            delivery.run_state(run).await,
            ("blocked".to_owned(), Some("budget_exhausted".to_owned())),
            "{node}"
        );
        let rerun = delivery
            .board()
            .rerun(delivery.project(), run.id, node, &actor())
            .await;
        assert!(
            matches!(rerun, Err(TaskError::NotRerunnable)),
            "{node}: {rerun:?}"
        );
        delivery.assert_nothing_to_claim(run).await;
    };

    // Before the Job of a rework.
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("wrong", "blocking", Some("developer"))], None),
    );
    delivery.run_to(run, "gate_implementation").await;
    exhausted(run, "developer").await;

    // At a gate, which records why.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "oracle_review").await;
    delivery.complete(&claim).await;
    exhausted(run, "gate_implementation").await;
    let decisions = delivery.decisions(run).await;
    assert_eq!(
        decisions[0].summary(),
        (
            "gate_implementation",
            "blocked_budget",
            None,
            "budget_exhausted"
        )
    );

    // Before any write of the CI step.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "gate_tests").await;
    delivery.complete(&claim).await;
    exhausted(run, "ci").await;
    assert!(delivery.tool_calls(run).await.is_empty());
    assert!(delivery.grant_roles(run).await.is_empty());
}

#[tokio::test]
async fn ambiguous_blocks_run() {
    let delivery = Delivery::new().await;
    let cases: [(&str, Vec<Value>, Option<ExitKind>); 3] = [
        (
            "unattributed finding",
            vec![blamed("unclear", "blocking", None)],
            None,
        ),
        (
            "conflicting responsibility",
            vec![
                blamed("one", "blocking", Some("developer")),
                blamed("other", "blocking", Some("qa")),
            ],
            None,
        ),
        (
            "a failed check that nothing explains",
            vec![],
            Some(ExitKind::TestFailed),
        ),
    ];
    for (name, findings, exit) in cases {
        let run = delivery.start_run().await;
        if let Some(exit) = exit {
            delivery.runner.fail_next(exit);
        }
        delivery
            .cluster
            .script(Role::Oracle, oracle(findings, None));

        let (_, outcome) = delivery.run_to(run, "gate_implementation").await;

        assert_eq!(
            outcome.result,
            blocked("ambiguous_classification"),
            "{name}"
        );
        let decisions = delivery.decisions(run).await;
        assert_eq!(
            decisions[0].summary(),
            (
                "gate_implementation",
                "blocked_ambiguous",
                None,
                "ambiguous_classification"
            ),
            "{name}"
        );
        assert_eq!(
            delivery.count_kind(run, "ambiguous_classification").await,
            1,
            "{name}"
        );
        assert_eq!(
            delivery.run_state(run).await,
            ("blocked".to_owned(), Some("step_rejected".to_owned())),
            "{name}"
        );
        assert_eq!(delivery.last_iteration(run).await, 0, "{name}");
        assert_eq!(delivery.all_jobs(run), 5, "{name}");
        delivery.assert_nothing_to_claim(run).await;
    }
}

/// A verdict that no longer matches the heads is never a pass, wherever it is read.
#[tokio::test]
async fn stale_verdict_never_passes() {
    let delivery = Delivery::new().await;

    for gate in ["gate_implementation", "gate_tests"] {
        let run = delivery.start_run().await;
        let claim = delivery.claim_step(run, gate).await;
        delivery.move_developer_head(run).await;
        let outcome = delivery.step_as_dispatched(&claim).await;
        assert_eq!(
            outcome.result,
            blocked("ambiguous_classification"),
            "{gate}"
        );
        delivery.assert_nothing_to_claim(run).await;
    }

    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "ci").await;
    delivery.move_developer_head(run).await;
    let pushes = delivery.pushes();
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_eq!(outcome.result, blocked("verdict_not_current"));
    assert_eq!(delivery.pushes(), pushes);
    assert!(delivery.tool_calls(run).await.is_empty());
    assert!(delivery.dispatches(run).is_empty());

    // Green CI of a head that is not the verified one any more.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "ci_gate").await;
    delivery.move_developer_head(run).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_eq!(outcome.result, blocked("ci_not_concluded"));
    let decisions = delivery.decisions(run).await;
    let last = decisions.last().expect("a decision");
    assert_eq!(
        last.summary(),
        ("ci_gate", "blocked_ci", None, "ci_not_concluded")
    );
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn rework_limit_blocks() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    for _ in 0..4 {
        delivery.cluster.script(
            Role::Oracle,
            oracle(vec![blamed("wrong", "blocking", Some("developer"))], None),
        );
    }

    for round in 0..4 {
        let (claim, outcome) = delivery.run_to(run, "gate_implementation").await;
        assert_eq!(claim.iteration, round);
        assert_eq!(outcome.result, gate_failed("developer"), "round {round}");
    }

    assert_eq!(
        delivery.run_state(run).await,
        (
            "blocked".to_owned(),
            Some("rework_limit_reached".to_owned())
        )
    );
    assert_eq!(delivery.count_kind(run, "rework_limit_reached").await, 1);
    assert_eq!(delivery.last_iteration(run).await, 3);
    assert_eq!(delivery.jobs(run, Role::Developer), 4);
    assert_eq!(delivery.jobs(run, Role::Qa), 1);
    assert_eq!(delivery.jobs(run, Role::Oracle), 4);
    delivery.assert_nothing_to_claim(run).await;
}

/// The two gates share the iteration numbers, so a run has at most four rework rounds.
#[tokio::test]
async fn rework_rounds_are_bounded() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let developer = || oracle(vec![blamed("wrong", "blocking", Some("developer"))], None);
    let qa = || oracle(vec![blamed("wrong", "blocking", Some("qa"))], Some(true));
    for act in [developer(), qa(), developer(), qa(), developer()] {
        delivery.cluster.script(Role::Oracle, act);
    }

    let mut gates = Vec::new();
    for _ in 0..60 {
        if delivery.run_state(run).await.0 != "running" {
            break;
        }
        let claim = delivery.claim(run).await;
        let outcome = delivery.step_as_dispatched(&claim).await;
        if claim.node_key.starts_with("gate_") {
            gates.push((claim.node_key.clone(), outcome.result));
        }
    }

    let failed = |node: &str, role: &str| (node.to_owned(), gate_failed(role));
    let passed = || ("gate_implementation".to_owned(), StepResult::GatePassed);
    assert_eq!(
        gates,
        [
            failed("gate_implementation", "developer"),
            passed(),
            failed("gate_tests", "qa"),
            failed("gate_implementation", "developer"),
            passed(),
            failed("gate_tests", "qa"),
            failed("gate_implementation", "developer"),
        ]
    );
    assert_eq!(
        delivery.run_state(run).await,
        (
            "blocked".to_owned(),
            Some("rework_limit_reached".to_owned())
        )
    );
    assert_eq!(delivery.jobs(run, Role::Developer), 3);
    assert_eq!(delivery.jobs(run, Role::Qa), 3);
    assert_eq!(delivery.jobs(run, Role::Oracle), 5);
    assert_eq!(delivery.all_jobs(run), 13);
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn environment_outcome_retries_then_blocks() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    for _ in 0..3 {
        delivery.runner.fail_next(ExitKind::InfraError);
    }
    let mut claim = delivery.claim_step(run, "paired_verify").await;
    for attempt in 1..=2 {
        let outcome = delivery.step_as_dispatched(&claim).await;
        assert!(
            transient(&outcome.result),
            "attempt {attempt}: {:?}",
            outcome.result
        );
        claim = delivery.claim(run).await;
        assert_eq!(claim.node_key, "paired_verify");
    }

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_eq!(outcome.result, blocked("environment_limit"));
    assert_eq!(delivery.runner.runs(), 3);
    assert_eq!(delivery.count_kind(run, "environment_limit").await, 1);
    assert_eq!(delivery.all_jobs(run), 4);
    assert_eq!(delivery.last_iteration(run).await, 0);
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn verify_errors_map() {
    let delivery = Delivery::new().await;

    // A recorded head that the mirror does not have, and one that holds no work.
    for (head, kind) in [
        ("f".repeat(40), "unknown_commit"),
        (delivery.world.main.clone(), "missing_contribution"),
    ] {
        let run = delivery.start_run().await;
        let claim = delivery.claim_step(run, "paired_verify").await;
        sqlx::query(
            "INSERT INTO olympus.role_branch_head (id, project_id, role_branch_id, head_sha, \
             files_changed, recorded_by, recorded_at) \
             SELECT $1, project_id, id, $2, 0, 'test', $3 FROM olympus.role_branch \
             WHERE run_id = $4 AND role = 'developer'",
        )
        .bind(Uuid::now_v7())
        .bind(&head)
        .bind(delivery.world.now())
        .bind(run.id.as_uuid())
        .execute(&delivery.world.db.admin)
        .await
        .expect("record a head");

        let outcome = delivery.step_as_dispatched(&claim).await;

        assert_eq!(outcome.result, blocked(kind), "{kind}");
        assert_eq!(delivery.all_jobs(run), 4, "{kind}");
        assert_eq!(delivery.runner.runs(), 0, "{kind}");
        delivery.assert_nothing_to_claim(run).await;
    }

    // A runner that is gone is tried again, and blocks at the last attempt.
    let run = delivery.start_run().await;
    delivery.runner.unavailable(3);
    let mut claim = delivery.claim_step(run, "paired_verify").await;
    for _ in 0..2 {
        let outcome = delivery.step_as_dispatched(&claim).await;
        assert!(transient(&outcome.result), "{:?}", outcome.result);
        claim = delivery.claim(run).await;
    }
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_eq!(outcome.result, blocked("environment_limit"));
    assert_eq!(delivery.runner.runs(), 3);
    assert_eq!(delivery.all_jobs(run), 4);
    assert!(delivery.verdicts(run).await.is_empty());
}

/// An Oracle finding that no role can fix blocks the run without a rework round.
async fn finding_blocks(responsible: &str, route: &str, reason: &str) {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("cannot", "blocking", Some(responsible))], None),
    );

    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;

    assert_eq!(outcome.result, blocked(reason));
    let decisions = delivery.decisions(run).await;
    assert_eq!(
        decisions[0].summary(),
        ("gate_implementation", route, Some(responsible), reason)
    );
    assert_eq!(delivery.count_kind(run, reason).await, 1);
    assert_eq!(delivery.last_iteration(run).await, 0);
    assert_eq!(delivery.all_jobs(run), 5);
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn environment_finding_blocks() {
    finding_blocks("environment", "blocked_environment", "environment_limit").await;
}

#[tokio::test]
async fn requirement_failure_blocks() {
    finding_blocks(
        "requirement",
        "blocked_requirement",
        "requirement_change_needed",
    )
    .await;
}

#[tokio::test]
async fn out_of_scope_is_linked_not_folded() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let follow_up = |severity: &str| {
        let mut found = blamed("out_of_scope", severity, None);
        found["detail"] = json!({"title": "Tidy the notes", "description": "Not part of this."});
        found
    };
    delivery
        .cluster
        .script(Role::Developer, reports(follow_up("info")));
    delivery
        .cluster
        .script(Role::Oracle, reports(follow_up("blocking")));
    let snapshot = async || -> (Value, i64) {
        sqlx::query_as(
            "SELECT r.task_snapshot, (SELECT count(*) FROM olympus.analyst_brief b \
             WHERE b.run_id = r.id) FROM olympus.run r WHERE r.id = $1",
        )
        .bind(run.id.as_uuid())
        .fetch_one(&delivery.world.db.admin)
        .await
        .expect("read the run")
    };
    let claim = delivery.claim_step(run, "developer").await;
    let before = snapshot().await;
    delivery.complete(&claim).await;

    // The run goes on: neither gate is stopped by it.
    delivery.claim_step(run, "ci").await;

    assert_eq!(snapshot().await, before);
    assert_eq!(before.1, 1);
    let links: Vec<(String, String)> = sqlx::query_as(
        "SELECT l.title, t.lifecycle::text FROM olympus.finding_link l \
         JOIN olympus.task t ON t.id = l.linked_task_id WHERE l.run_id = $1",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the links");
    assert_eq!(links, [("Tidy the notes".to_owned(), "draft".to_owned())]);
    assert_eq!(delivery.steps(run).await.len(), 15);
    assert_eq!(delivery.all_jobs(run), 5);
}

#[tokio::test]
async fn scope_change_blocks_until_owner() {
    let delivery = Delivery::new().await;
    for role in [Role::Developer, Role::Qa] {
        let run = delivery.start_run().await;
        delivery.cluster.script(
            role,
            reports(blamed("scope_change_requested", "info", None)),
        );

        let (_, outcome) = delivery.run_to(run, "gate_implementation").await;

        assert_eq!(
            outcome.result,
            blocked("scope_change_requested"),
            "{role:?}"
        );
        let decisions = delivery.decisions(run).await;
        assert_eq!(
            decisions[0].summary(),
            (
                "gate_implementation",
                "blocked_scope_change",
                None,
                "scope_change_requested"
            )
        );
        delivery.assert_nothing_to_claim(run).await;

        delivery.rerun(run, "gate_implementation").await;
        let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
        assert_eq!(
            outcome.result,
            blocked("scope_change_requested"),
            "{role:?}"
        );
        assert_eq!(delivery.all_jobs(run), 5, "{role:?}");

        delivery
            .board()
            .cancel_run(delivery.project(), run.id, "the brief changes", &actor())
            .await
            .expect("cancel the run");
        assert_eq!(delivery.run_state(run).await.0, "cancelled");
    }
}

#[tokio::test]
async fn oracle_finding_routes_like_verdict_failure() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("unsafe", "blocking", Some("developer"))], None),
    );

    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;

    assert_eq!(delivery.verdict(run).await.outcome, "pass");
    assert_eq!(outcome.result, gate_failed("developer"));
    let (claim, outcome) = delivery.run_to(run, "developer").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(claim.iteration, 1);
    let input = delivery
        .findings_input(run, Role::Developer)
        .expect("findings.json");
    assert_eq!(kinds_of(&input), ["unsafe"]);
    assert_eq!(input["checks"], json!([]));
}

/// The ids of the rows of a run and the content of those rows.
async fn rows(
    delivery: &Delivery,
    table: &str,
    run: Run,
    ids: Option<&[Uuid]>,
) -> Vec<(Uuid, Value)> {
    let sql = format!(
        "SELECT t.id, to_jsonb(t) FROM {table} t WHERE ($2::uuid[] IS NULL OR t.id = ANY($2)) \
         AND {} ORDER BY t.id",
        match table {
            "olympus.step_receipt" =>
                "t.step_id IN (SELECT id FROM olympus.step WHERE run_id = $1)",
            "olympus.attempt" => "t.step_id IN (SELECT id FROM olympus.step WHERE run_id = $1)",
            _ => "t.run_id = $1",
        }
    );
    sqlx::query_as(&sql)
        .bind(run.id.as_uuid())
        .bind(ids)
        .fetch_all(&delivery.world.db.admin)
        .await
        .expect("read rows")
}

const EVIDENCE: [&str; 5] = [
    "olympus.verification_verdict",
    "olympus.finding",
    "olympus.step_receipt",
    "olympus.artifact",
    "olympus.attempt",
];

async fn evidence(delivery: &Delivery, run: Run) -> Vec<(&'static str, Vec<(Uuid, Value)>)> {
    let mut all = Vec::new();
    for table in EVIDENCE {
        all.push((table, rows(delivery, table, run, None).await));
    }
    all
}

async fn assert_unchanged(
    delivery: &Delivery,
    run: Run,
    before: &[(&'static str, Vec<(Uuid, Value)>)],
) {
    for (table, expected) in before {
        assert!(!expected.is_empty(), "{table}");
        let ids: Vec<Uuid> = expected.iter().map(|row| row.0).collect();
        let now = rows(delivery, table, run, Some(&ids)).await;
        assert_eq!(&now, expected, "{table}");
    }
}

#[tokio::test]
async fn rework_keeps_run_task_and_history() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("wrong", "blocking", Some("developer"))], None),
    );
    delivery.run_to(run, "gate_implementation").await;
    let settled = async |ids: Option<Vec<Uuid>>| -> Vec<(Uuid, Value)> {
        sqlx::query_as(
            "SELECT s.id, to_jsonb(s) FROM olympus.step s WHERE s.run_id = $1 AND \
             CASE WHEN $2::uuid[] IS NULL THEN s.status IN ('succeeded', 'rejected') \
             ELSE s.id = ANY($2) END ORDER BY s.id",
        )
        .bind(run.id.as_uuid())
        .bind(ids)
        .fetch_all(&delivery.world.db.admin)
        .await
        .expect("read the steps")
    };
    let steps = settled(None).await;
    assert_eq!(steps.len(), 8);
    let before = evidence(&delivery, run).await;

    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;

    assert_eq!(outcome.result, StepResult::GatePassed);
    let ids = steps.iter().map(|row| row.0).collect();
    assert_eq!(settled(Some(ids)).await, steps);
    assert_unchanged(&delivery, run, &before).await;
    let runs: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM olympus.run WHERE task_id = $1")
        .bind(run.task_id.as_uuid())
        .fetch_all(&delivery.world.db.admin)
        .await
        .expect("read the runs");
    assert_eq!(runs, [run.id.as_uuid()]);
}

#[tokio::test]
async fn prior_evidence_is_immutable() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let mut follow_up = blamed("out_of_scope", "info", None);
    follow_up["detail"] = json!({"title": "Later", "description": "Not part of this."});
    delivery.cluster.script(Role::Developer, reports(follow_up));
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("wrong", "blocking", Some("developer"))], None),
    );
    delivery.cluster.script(
        Role::Oracle,
        oracle(
            vec![blamed("wrong_check", "blocking", Some("qa"))],
            Some(true),
        ),
    );
    delivery.run_to(run, "gate_implementation").await;
    let before = evidence(&delivery, run).await;

    delivery.run_to(run, "gate_tests").await;
    delivery.run_to(run, "qa").await;
    let (_, outcome) = delivery.run_to(run, "gate_tests").await;

    assert_eq!(outcome.result, StepResult::GatePassed);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    assert_eq!(delivery.jobs(run, Role::Qa), 2);
    assert_unchanged(&delivery, run, &before).await;
    for table in ["qa_check_review", "rework_decision", "finding_link"] {
        let count = delivery
            .world
            .count(&format!("SELECT count(*) FROM olympus.{table}"))
            .await;
        assert!(count > 0, "{table}");
        for sql in [
            format!("UPDATE olympus.{table} SET run_id = run_id"),
            format!("DELETE FROM olympus.{table}"),
        ] {
            let done = sqlx::query(&sql).execute(&delivery.world.db.app).await;
            assert!(done.is_err(), "{sql}");
        }
    }
}

/// Evaluates one claim six times at once and twice after, and returns the one result.
async fn evaluate_often(delivery: &Delivery, claim: &olympus_app::execution::Claim) -> StepResult {
    let handlers: Vec<_> = (0..6)
        .map(|_| delivery.steps_with(Limits::default()))
        .collect();
    let at_once = join_all(handlers.iter().map(|steps| steps.handle(claim)));
    let mut outcomes = within("the gate evaluations", at_once).await;
    for _ in 0..2 {
        outcomes.push(delivery.handle(claim).await);
    }
    let first = outcomes[0].result.clone();
    for outcome in outcomes {
        assert_eq!(outcome.result, first);
    }
    first
}

#[tokio::test]
async fn duplicate_gate_evaluation_is_idempotent() {
    let delivery = Delivery::new().await;

    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("unclear", "blocking", None)], None),
    );
    let claim = delivery.claim_step(run, "gate_implementation").await;
    assert_eq!(
        evaluate_often(&delivery, &claim).await,
        blocked("ambiguous_classification")
    );
    // The stored decision stands, whatever changed after it.
    delivery.move_developer_head(run).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_eq!(outcome.result, blocked("ambiguous_classification"));
    assert_eq!(delivery.decisions(run).await.len(), 1);
    assert_eq!(
        delivery.count_kind(run, "ambiguous_classification").await,
        1
    );

    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "ci").await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    delivery.conclude(run, "failure", &RED);
    let (_, outcome) = delivery.look(run).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "ci_gate");
    let before = delivery.decisions(run).await.len();
    assert_eq!(
        evaluate_often(&delivery, &claim).await,
        gate_failed("ci_failed")
    );
    assert_eq!(delivery.decisions(run).await.len(), before + 1);
    assert_eq!(delivery.count_kind(run, "ci_failed").await, 1);
    delivery.step_as_dispatched(&claim).await;
    assert_eq!(delivery.last_iteration(run).await, 1);
    assert_eq!(delivery.all_jobs(run), 5);
}

#[tokio::test]
async fn review_of_a_verdict_the_attempt_did_not_get_is_refused() {
    let delivery = Delivery::new().await;
    let gates = PgDeliveryLedger::new(delivery.world.db.app.clone(), delivery.world.clock.clone());
    let run = delivery.start_run().await;
    delivery.runner.fail_next(ExitKind::TestFailed);
    delivery.cluster.script(
        Role::Oracle,
        oracle(
            vec![blamed("wrong_answer", "blocking", Some("developer"))],
            None,
        ),
    );
    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
    assert_eq!(outcome.result, gate_failed("developer"));
    let earlier = delivery.verdict(run).await.id;
    let oracle_claim = delivery.claim_step(run, "oracle_review").await;
    delivery.complete(&oracle_claim).await;
    let given = delivery.verdict(run).await.id;
    assert_ne!(earlier, given, "the rework gives a second verdict");
    let owner = actor();
    let record = |verdict_id| {
        let review = NewQaReview {
            verdict_id,
            approved: true,
            rationale: "The check asked for the wrong answer.".to_owned(),
        };
        gates.record_qa_review(&owner, run.id, oracle_claim.attempt_id, review)
    };
    let reviews = "SELECT count(*) FROM olympus.qa_check_review";

    let refused = record(earlier).await;

    assert!(
        matches!(refused, Err(ReviewError::VerdictNotGiven)),
        "{refused:?}"
    );
    assert_eq!(delivery.world.count(reviews).await, 0);
    record(given).await.expect("review the given verdict");
    assert_eq!(delivery.world.count(reviews).await, 1);
}
