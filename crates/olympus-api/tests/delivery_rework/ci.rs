//! The CI step: what it publishes and scans, how it waits and what it takes as a success (T8,
//! pull request C). Each case counts the Jobs and the provider calls.

use std::{collections::BTreeMap, sync::atomic::Ordering};

use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::delivery::ports::DeliveryAdmin;
use olympus_domain::{
    tools::{OperationKind, ci_input, required_permissions},
    workflow::{roles::Role, step_result::StepResult},
};
use olympus_postgres::delivery::PgDeliveryAdmin;
use olympus_testkit::github::Endpoint;
use serde_json::{Value, json};
use sqlx::Row;
use std::time::Duration;

use crate::{
    cluster::Act,
    flow::{GREEN, RED, blamed, gate_failed, oracle, transient},
    support::{DEVELOPER_PATH, Delivery, OTHER_REPO, QA_PATH, REPO, Run, actor, blocked, within},
};

const WIDGET_WORKFLOW: &str = "candidate-build.yml";

fn done(operations: &[&str]) -> Vec<(String, String)> {
    operations
        .iter()
        .map(|operation| ((*operation).to_owned(), "succeeded".to_owned()))
        .collect()
}

fn detail(conclusion: &str, run_conclusion: &str, head: &str, check: &str) -> Value {
    json!({
        "ci_conclusion": conclusion,
        "head_sha": head,
        "run_conclusion": run_conclusion,
        "checks": [{"status": "completed", "conclusion": check}]
    })
}

/// A run whose `ci` step dispatched CI and waits for it.
async fn dispatched(delivery: &Delivery) -> (Run, String) {
    let run = delivery.start_run().await;
    let (_, outcome) = delivery.run_to(run, "ci").await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    let head = delivery.verdict(run).await.composed;
    assert_eq!(delivery.dispatches(run).len(), 1);
    (run, head)
}

/// Another workflow run on the head, as anyone with the permission can start it.
async fn dispatch_beside(delivery: &Delivery, run: Run, key: &str) -> u64 {
    let github = delivery.world.client();
    let token = github
        .installation_token(REPO, &required_permissions(OperationKind::CiStart))
        .await
        .expect("a token");
    let inputs = BTreeMap::from([("olympus_operation_key".to_owned(), key.to_owned())]);
    let branch = delivery.integration_branch(run).await;
    github
        .dispatch_workflow(&token, WIDGET_WORKFLOW, &branch, &inputs)
        .await
        .expect("dispatch")
        .expect("a run id")
}

#[tokio::test]
async fn full_run_reaches_approval() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    // A remark does not fail a passing verdict.
    delivery.cluster.script(
        Role::Oracle,
        oracle(vec![blamed("remark", "warning", Some("developer"))], None),
    );

    let approval = delivery.claim_step(run, "approval").await;

    assert_eq!(approval.iteration, 0);
    let steps = delivery.steps(run).await;
    let succeeded = steps.iter().filter(|step| step.2 == "succeeded").count();
    assert_eq!(succeeded, 13, "{steps:?}");
    assert_eq!(steps.len(), 15);
    let decisions = delivery.decisions(run).await;
    let summaries: Vec<_> = decisions.iter().map(|found| found.summary()).collect();
    assert_eq!(
        summaries,
        [
            ("gate_implementation", "pass", None, "pass"),
            ("gate_tests", "pass", None, "pass"),
            ("ci_gate", "pass", None, "pass"),
        ]
    );
    for role in crate::support::ROLES {
        assert_eq!(delivery.jobs(run, role), 1, "{role:?}");
    }
    assert_eq!(delivery.runner.runs(), 1);
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.pull_requests().len(), 1);
    // CI on the integration branch and the candidate build on `main`.
    let refs: Vec<String> = delivery
        .dispatches(run)
        .into_iter()
        .map(|sent| sent.git_ref)
        .collect();
    let branch = delivery.integration_branch(run).await;
    assert_eq!(refs, [branch, "main".to_owned()]);
}

#[tokio::test]
async fn ci_publishes_and_dispatches_once() {
    let delivery = Delivery::new().await;

    sqlx::query("DELETE FROM olympus.project_repository")
        .execute(&delivery.world.db.admin)
        .await
        .expect("remove the repository");
    let run = delivery.start_run().await;
    let (_, outcome) = delivery.run_to(run, "ci").await;
    assert_eq!(outcome.result, blocked("repository_missing"));
    assert!(delivery.grant_roles(run).await.is_empty());
    assert!(delivery.tool_calls(run).await.is_empty());
    assert_eq!(delivery.pushes(), 0);
    PgDeliveryAdmin::new(delivery.world.db.app.clone(), delivery.world.clock.clone())
        .set_repository(&actor(), &delivery.world.slug, REPO, WIDGET_WORKFLOW, None)
        .await
        .expect("set the repository");

    let (run, head) = dispatched(&delivery).await;
    let verdict = delivery.verdict(run).await;
    let branch = delivery.integration_branch(run).await;
    assert_eq!(
        delivery.world.github.branch_tip(REPO, &branch),
        Some(head.clone())
    );
    let pulls = delivery.pull_requests();
    assert_eq!(pulls.len(), 1);
    assert_eq!(pulls[0]["head"]["ref"], json!(branch));
    assert_eq!(pulls[0]["head"]["sha"], json!(head));
    assert_eq!(pulls[0]["base"]["ref"], "main");
    let title = pulls[0]["title"].as_str().expect("a title");
    assert!(title.starts_with("FIXTURE-") && title.ends_with(": verified changes"));
    let body = pulls[0]["body"].as_str().expect("a body");
    for part in [&run.id.to_string(), &verdict.developer_sha, &verdict.qa_sha] {
        assert!(body.contains(part.as_str()), "{body}");
    }
    let sent = delivery.dispatches(run).remove(0);
    assert_eq!(sent.workflow, WIDGET_WORKFLOW);
    assert_eq!(sent.git_ref, branch);
    assert_eq!(sent.head_sha, head);
    assert_eq!(
        sent.inputs,
        BTreeMap::from([
            (
                "olympus_operation_key".to_owned(),
                ci_input(run.id, "ci", 0, &head)
            ),
            ("source_sha".to_owned(), head.clone()),
            ("olympus_run_id".to_owned(), run.id.to_string()),
        ])
    );
    let calls = done(&["git_push", "pr_open", "ci_start"]);
    assert_eq!(delivery.tool_calls(run).await, calls);
    assert_eq!(delivery.grant_roles(run).await, ["integration"]);

    delivery.conclude(run, "success", &GREEN);
    let (_, outcome) = delivery.look(run).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(
        outcome.detail,
        detail("success", "success", &head, "success")
    );
    assert_eq!(delivery.tool_calls(run).await, calls);
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.all_jobs(run), 5);
}

/// What the deferred step holds.
async fn waiting(delivery: &Delivery, run: Run) -> (String, Option<String>, DateTime<Utc>, i32) {
    let row = sqlx::query(
        "SELECT status::text AS status, lease_owner, available_at, \
         max_attempts - attempt_count AS left_over FROM olympus.step \
         WHERE run_id = $1 AND node_key = 'ci'",
    )
    .bind(run.id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("read the step");
    (
        row.get("status"),
        row.get("lease_owner"),
        row.get("available_at"),
        row.get("left_over"),
    )
}

#[tokio::test]
async fn ci_waits_without_holding_the_step() {
    let delivery = Delivery::new().await;
    let (run, _) = dispatched(&delivery).await;
    let deferred = || {
        (
            "ready".to_owned(),
            None,
            delivery.world.now() + TimeDelta::seconds(60),
            3,
        )
    };
    assert_eq!(waiting(&delivery, run).await, deferred());

    // Each look has new ports, as a restarted orchestrator has them.
    for _ in 0..2 {
        let (_, outcome) = delivery.look(run).await;
        assert!(transient(&outcome.result), "{:?}", outcome.result);
        assert_eq!(waiting(&delivery, run).await, deferred());
    }

    let causes: Vec<String> = sqlx::query_scalar(
        "SELECT cause FROM olympus.execution_history \
         WHERE run_id = $1 AND event_name = 'workflow.step.deferred'",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the history");
    assert_eq!(causes, ["ci_pending"; 3]);
    assert_eq!(delivery.dispatches(run).len(), 1);
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.pull_requests().len(), 1);
    assert_eq!(
        delivery.tool_calls(run).await,
        done(&["git_push", "pr_open", "ci_start"])
    );
    assert_eq!(delivery.all_jobs(run), 5);
}

fn assert_published_once(delivery: &Delivery, run: Run) {
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.pull_requests().len(), 1);
    assert_eq!(delivery.dispatches(run).len(), 1);
}

/// Waits until the CI operation of the run is stored as `uncertain`.
async fn uncertain_dispatch(delivery: &Delivery, run: Run) {
    let stored = async {
        loop {
            let found: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM olympus.operation \
                 WHERE run_id = $1 AND kind = 'tool_ci_start' AND state = 'uncertain')",
            )
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("read the operation");
            if found {
                break;
            }
            tokio::task::yield_now().await;
        }
    };
    within("storing the CI operation as uncertain", stored).await;
}

#[tokio::test]
async fn ci_wait_survives_restart() {
    let delivery = Delivery::new().await;

    // A stale worker writes nothing.
    let run = delivery.start_run().await;
    let stale = delivery.claim_step(run, "ci").await;
    delivery.reserve(&stale).await;
    delivery.lose_leases().await;
    let live = delivery.claim(run).await;
    let outcome = delivery.handle(&stale).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert!(delivery.tool_calls(run).await.is_empty());
    assert_eq!(delivery.pushes(), 0);

    // Stopped while its call is accepted and not yet performed.
    delivery.stop_worker().await;
    delivery.reserve(&live).await;
    {
        let mut work = Box::pin(delivery.handle(&live));
        delivery.polls(&mut work, 2).await;
    }
    delivery.lose_leases().await;
    delivery.start_worker(Duration::from_secs(3600));
    let (_, outcome) = delivery.look(run).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_published_once(&delivery, run);
    delivery.conclude(run, "success", &GREEN);
    let (_, outcome) = delivery.look(run).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_published_once(&delivery, run);

    // Stopped after the dispatch was sent and before its answer arrived.
    delivery.stop_worker().await;
    delivery.start_worker(Duration::from_millis(50));
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "ci").await;
    delivery.reserve(&claim).await;
    delivery.world.github.lose_response(Endpoint::Dispatch, 1);
    let pushes = delivery.pushes();
    {
        let mut work = Box::pin(delivery.handle(&claim));
        for _ in 0..1000 {
            if !delivery.dispatches(run).is_empty() {
                break;
            }
            delivery.polls(&mut work, 1).await;
        }
    }
    assert_eq!(delivery.dispatches(run).len(), 1);
    // The fake records a dispatch before its answer breaks. The worker must have seen the loss
    // before the clock moves: the settle time of the operation counts from the clock of that
    // moment, and the clock stands still afterwards.
    uncertain_dispatch(&delivery, run).await;
    delivery.lose_leases().await;
    let (_, outcome) = delivery.look(run).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    delivery.conclude(run, "success", &GREEN);
    let (_, outcome) = delivery.look(run).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.dispatches(run).len(), 1);
    assert_eq!(delivery.pushes(), pushes + 1);
    assert_eq!(delivery.pull_requests().len(), 2);
    assert_eq!(delivery.all_jobs(run), 5);
}

#[tokio::test]
async fn ci_call_never_performed_is_retried_then_blocks() {
    let delivery = Delivery::new().await;
    delivery.stop_worker().await;
    let run = delivery.start_run().await;
    let mut claim = delivery.claim_step(run, "ci").await;
    for attempt in 1..=3 {
        delivery.reserve(&claim).await;
        let outcome = {
            let mut work = Box::pin(delivery.handle(&claim));
            delivery.polls(&mut work, 2).await;
            delivery.world.advance(59);
            delivery.polls(&mut work, 3).await;
            delivery.world.advance(2);
            work.await
        };
        delivery.commit_outcome(&claim, &outcome).await;
        if attempt < 3 {
            assert!(
                transient(&outcome.result),
                "{attempt}: {:?}",
                outcome.result
            );
            claim = delivery.claim(run).await;
            assert_eq!(claim.node_key, "ci");
        } else {
            assert_eq!(outcome.result, blocked("tool_failed"));
        }
    }
    assert_eq!(delivery.count_kind(run, "tool_failed").await, 1);
    assert_eq!(delivery.pushes(), 0);
    assert!(delivery.dispatches(run).is_empty());
    delivery.assert_nothing_to_claim(run).await;

    // A dispatch that GitHub refuses ends the same way, after one push and one pull request.
    delivery.start_worker(Duration::from_secs(3600));
    // The accepted calls of the stopped attempts have no live claim: they are denied.
    let run = delivery.start_run().await;
    for _ in 0..3 {
        delivery.world.github.fail_next(Endpoint::Dispatch, 422);
    }
    let mut claim = delivery.claim_step(run, "ci").await;
    for attempt in 1..=3 {
        let outcome = delivery.step_as_dispatched(&claim).await;
        if attempt < 3 {
            assert!(
                transient(&outcome.result),
                "{attempt}: {:?}",
                outcome.result
            );
            claim = delivery.claim(run).await;
        } else {
            assert_eq!(outcome.result, blocked("tool_failed"));
        }
    }
    assert!(delivery.dispatches(run).is_empty());
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.pull_requests().len(), 1);
    assert_eq!(delivery.all_jobs(run), 5);
}

/// The instant at which the dispatch of the run was acknowledged.
async fn dispatched_at(delivery: &Delivery, run: Run) -> DateTime<Utc> {
    sqlx::query_scalar(
        "SELECT finished_at FROM olympus.tool_call WHERE run_id = $1 AND operation = 'ci_start'",
    )
    .bind(run.id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the dispatch")
}

#[tokio::test]
async fn ci_timeout_blocks() {
    let delivery = Delivery::new().await;
    let (run, _) = dispatched(&delivery).await;
    let start = dispatched_at(&delivery, run).await;
    let advance_to = |seconds: i64| {
        let left = start + TimeDelta::seconds(seconds) - delivery.world.now();
        delivery.world.advance(left.num_seconds());
    };

    // A failed read does not conclude anything.
    delivery.world.github.fail_next(Endpoint::CheckRuns, 500);
    delivery.world.github.fail_next(Endpoint::Runs, 500);
    let (_, outcome) = delivery.look(run).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);

    advance_to(1799);
    let (_, outcome) = delivery.look(run).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);

    advance_to(1861);
    let (_, outcome) = delivery.look(run).await;

    assert_eq!(outcome.result, blocked("ci_timeout"));
    assert_eq!(delivery.count_kind(run, "ci_timeout").await, 1);
    assert_eq!(
        delivery.run_state(run).await,
        ("blocked".to_owned(), Some("step_rejected".to_owned()))
    );
    assert_published_once(&delivery, run);
    assert_eq!(delivery.all_jobs(run), 5);
    delivery.assert_nothing_to_claim(run).await;
}

/// Success needs the dispatched run of this step and the checks of the exact composed head.
#[tokio::test]
async fn ci_ignores_early_success() {
    let delivery = Delivery::new().await;
    let (run, head) = dispatched(&delivery).await;
    let github = &delivery.world.github;
    let own = delivery.dispatches(run).remove(0).run_id;
    let checks = |runs: &[(&str, Option<&str>)]| github.set_check_runs(REPO, &head, runs);
    let pending = async |what: &str| {
        let (_, outcome) = delivery.look(run).await;
        assert!(transient(&outcome.result), "{what}: {:?}", outcome.result);
    };

    checks(&GREEN);
    pending("green checks and a queued run").await;
    let beside = dispatch_beside(&delivery, run, "another operation").await;
    github.complete_run(REPO, beside, "success");
    pending("another run of the head succeeded").await;
    checks(&[]);
    github.complete_run(REPO, own, "success");
    pending("no check of the head").await;
    github.set_check_runs(REPO, &delivery.world.main, &GREEN);
    pending("green checks of another commit").await;
    checks(&[("completed", Some("success")), ("in_progress", None)]);
    pending("a check still runs").await;

    checks(&GREEN);
    let (_, outcome) = delivery.look(run).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(
        outcome.detail,
        detail("success", "success", &head, "success")
    );
    assert_eq!(delivery.all_jobs(run), 5);
}

#[tokio::test]
async fn ci_failed_run_beats_green_checks() {
    let delivery = Delivery::new().await;
    for (run_conclusion, checks, check) in [
        ("failure", GREEN, "success"),
        ("cancelled", GREEN, "success"),
        ("success", RED, "failure"),
    ] {
        let (run, head) = dispatched(&delivery).await;
        delivery.conclude(run, run_conclusion, &checks);

        let (_, outcome) = delivery.look(run).await;

        assert_eq!(outcome.result, StepResult::Succeeded, "{run_conclusion}");
        assert_eq!(
            outcome.detail,
            detail("failure", run_conclusion, &head, check)
        );
        let claim = delivery.claim(run).await;
        assert_eq!(claim.node_key, "ci_gate");
        let outcome = delivery.step_as_dispatched(&claim).await;
        assert_eq!(outcome.result, gate_failed("ci_failed"), "{run_conclusion}");
    }

    // Of two runs with one title the newer dispatch counts.
    let (run, head) = dispatched(&delivery).await;
    let older = delivery.dispatches(run).remove(0).run_id;
    let newer = dispatch_beside(&delivery, run, &ci_input(run.id, "ci", 0, &head)).await;
    assert!(newer > older);
    delivery.world.github.complete_run(REPO, older, "success");
    delivery.world.github.set_check_runs(REPO, &head, &GREEN);
    let (_, outcome) = delivery.look(run).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    delivery.world.github.complete_run(REPO, newer, "failure");
    let (_, outcome) = delivery.look(run).await;
    assert_eq!(
        outcome.detail,
        detail("failure", "failure", &head, "success")
    );
}

#[tokio::test]
async fn failed_ci_routes_to_developer() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let mut heads: Vec<String> = Vec::new();

    for round in 0..4 {
        let (_, outcome) = delivery.run_to(run, "ci").await;
        assert!(
            transient(&outcome.result),
            "round {round}: {:?}",
            outcome.result
        );
        let head = delivery.verdict(run).await.composed;
        assert!(!heads.contains(&head), "round {round}");
        let branch = delivery.integration_branch(run).await;
        assert_eq!(
            delivery.world.github.branch_tip(REPO, &branch),
            Some(head.clone())
        );
        if let Some(last) = heads.last() {
            let input = delivery
                .findings_input(run, Role::Developer)
                .expect("findings.json");
            assert_eq!(
                input["ci"],
                json!({
                    "conclusion": "failure",
                    "head_sha": last,
                    "checks": [{"status": "completed", "conclusion": "failure"}]
                }),
                "round {round}"
            );
        }
        delivery.conclude(run, "failure", &RED);
        let (_, outcome) = delivery.look(run).await;
        assert_eq!(outcome.result, StepResult::Succeeded, "round {round}");
        let (claim, outcome) = delivery.run_to(run, "ci_gate").await;
        assert_eq!(outcome.result, gate_failed("ci_failed"), "round {round}");
        assert_eq!(claim.iteration, round);
        assert_eq!(delivery.count_kind(run, "ci_failed").await, heads.len() + 1);
        let decisions = delivery.decisions(run).await;
        let last = decisions.last().expect("a decision");
        assert_eq!(
            last.summary(),
            ("ci_gate", "ci_developer", None, "ci_failed")
        );
        heads.push(head);
    }

    assert_eq!(
        delivery.run_state(run).await,
        (
            "blocked".to_owned(),
            Some("rework_limit_reached".to_owned())
        )
    );
    assert_eq!(delivery.jobs(run, Role::Developer), 4);
    assert_eq!(delivery.jobs(run, Role::Qa), 1);
    assert_eq!(delivery.jobs(run, Role::Oracle), 4);
    assert_eq!(delivery.dispatches(run).len(), 4);
    assert_eq!(delivery.pushes(), 4);
    assert_eq!(delivery.pull_requests().len(), 1);
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn ci_failed_unchanged_blocks() {
    let delivery = Delivery::new().await;
    let (run, head) = dispatched(&delivery).await;
    delivery.conclude(run, "failure", &RED);
    delivery.look(run).await;
    delivery
        .cluster
        .script(Role::Developer, Act::work(|work| work.edits.clear()));
    let (_, outcome) = delivery.run_to(run, "ci_gate").await;
    assert_eq!(outcome.result, gate_failed("ci_failed"));

    // The same head is dispatched again, without a second push.
    let (_, outcome) = delivery.run_to(run, "ci").await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_eq!(delivery.verdict(run).await.composed, head);
    assert_eq!(delivery.dispatches(run).len(), 2);
    assert_eq!(delivery.pushes(), 1);
    // The red check of the first dispatch stays on the head.
    let second = delivery.dispatches(run).remove(1).run_id;
    delivery.world.github.complete_run(REPO, second, "success");
    let (_, outcome) = delivery.look(run).await;

    assert_eq!(outcome.result, blocked("ci_failed_unchanged"));
    assert_eq!(delivery.count_kind(run, "ci_failed_unchanged").await, 1);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    assert_eq!(delivery.last_iteration(run).await, 1);
    delivery.assert_nothing_to_claim(run).await;

    // The owner ran the failed jobs again on GitHub and then the step.
    delivery.world.github.set_check_runs(REPO, &head, &GREEN);
    delivery.rerun(run, "ci").await;
    let (_, outcome) = delivery.look(run).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    delivery.conclude(run, "success", &GREEN);
    let (_, outcome) = delivery.look(run).await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    let (_, outcome) = delivery.run_to(run, "ci_gate").await;
    assert_eq!(outcome.result, StepResult::GatePassed);
    assert_eq!(delivery.dispatches(run).len(), 3);
    assert_eq!(delivery.pushes(), 1);
    assert_eq!(delivery.pull_requests().len(), 1);
}

/// A role that commits `token` and takes it out again, in a bundle of its own.
fn leaking(path: &'static str, leak: &'static str, token: Option<String>) -> Act {
    Act::work(move |work| {
        let token = token.unwrap_or_else(|| work.token.clone());
        work.history = vec![
            vec![(leak.to_owned(), Some(format!("token = {token}\n")))],
            vec![
                (leak.to_owned(), None),
                (path.to_owned(), Some("pub fn feature() {}\n".to_owned())),
            ],
        ];
    })
}

/// The push sends every commit, so a token that a later commit removed still leaves.
#[tokio::test]
async fn token_in_any_pushed_commit_blocks_the_publication() {
    const DEVELOPER_LEAK: &str = "src/debug.txt";
    const QA_LEAK: &str = "tests/acceptance/debug.txt";
    let delivery = Delivery::new().await;

    for case in ["developer", "qa", "earlier round", "another attempt"] {
        let run = delivery.start_run().await;
        match case {
            "developer" | "earlier round" => delivery.cluster.script(
                Role::Developer,
                leaking(DEVELOPER_PATH, DEVELOPER_LEAK, None),
            ),
            "qa" => delivery
                .cluster
                .script(Role::Qa, leaking(QA_PATH, QA_LEAK, None)),
            _ => {
                let claim = delivery.claim_step(run, "analysis").await;
                delivery.complete(&claim).await;
                let token = delivery.cluster.seen(run.id, Role::Explorer)[0]
                    .token
                    .clone();
                delivery.cluster.script(
                    Role::Developer,
                    leaking(DEVELOPER_PATH, DEVELOPER_LEAK, Some(token)),
                );
            }
        }
        if case == "earlier round" {
            delivery.cluster.script(
                Role::Oracle,
                oracle(vec![blamed("wrong", "blocking", Some("developer"))], None),
            );
            delivery.run_to(run, "gate_implementation").await;
        }
        let claim = delivery.claim_step(run, "ci").await;
        let jobs = delivery.all_jobs(run);
        let mark = delivery.world.mark();

        let outcome = delivery.step_as_dispatched(&claim).await;

        assert_eq!(outcome.result, blocked("untrusted_result"), "{case}");
        assert_eq!(
            delivery.count_kind(run, "untrusted_result").await,
            1,
            "{case}"
        );
        assert!(delivery.tool_calls(run).await.is_empty(), "{case}");
        delivery.world.assert_no_calls_since(mark, case);
        assert_eq!(delivery.all_jobs(run), jobs, "{case}");
        delivery.assert_nothing_to_claim(run).await;

        delivery.rerun(run, "ci").await;
        let (_, outcome) = delivery.run_to(run, "ci").await;
        assert_eq!(outcome.result, blocked("untrusted_result"), "{case}");
        delivery.world.assert_no_calls_since(mark, case);
    }
    assert_eq!(delivery.pushes(), 0);
    assert!(delivery.pull_requests().is_empty());

    // The same history without a token is published.
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Developer,
        leaking(
            DEVELOPER_PATH,
            DEVELOPER_LEAK,
            Some("not a token".to_owned()),
        ),
    );
    let (_, outcome) = delivery.run_to(run, "ci").await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_published_once(&delivery, run);
}

/// A role whose own bundle names its token outside the content of every file: in the message of
/// a commit, or in the name of a file that a later commit removes.
fn naming_the_token(in_message: bool) -> Act {
    Act::work(move |work| {
        let file = if in_message {
            "src/debug.txt".to_owned()
        } else {
            format!("src/{}", work.token)
        };
        if in_message {
            work.message = format!("debug {}", work.token);
        }
        work.history = vec![
            vec![(file.clone(), Some("debug\n".to_owned()))],
            vec![
                (file, None),
                (
                    DEVELOPER_PATH.to_owned(),
                    Some("pub fn feature() {}\n".to_owned()),
                ),
            ],
        ];
    })
}

#[tokio::test]
async fn token_in_a_message_or_a_path_blocks_the_publication() {
    let delivery = Delivery::new().await;
    for (case, in_message) in [("commit message", true), ("changed path", false)] {
        let run = delivery.start_run().await;
        delivery
            .cluster
            .script(Role::Developer, naming_the_token(in_message));
        let claim = delivery.claim_step(run, "ci").await;
        let jobs = delivery.all_jobs(run);
        let mark = delivery.world.mark();

        let outcome = delivery.step_as_dispatched(&claim).await;

        assert_eq!(outcome.result, blocked("untrusted_result"), "{case}");
        assert!(delivery.tool_calls(run).await.is_empty(), "{case}");
        assert!(delivery.grant_roles(run).await.is_empty(), "{case}");
        delivery.world.assert_no_calls_since(mark, case);
        assert_eq!(delivery.all_jobs(run), jobs, "{case}");
        delivery.assert_nothing_to_claim(run).await;
    }
    assert_eq!(delivery.pushes(), 0);
}

#[tokio::test]
async fn pushed_content_is_scanned_until_the_push_succeeded() {
    let delivery = Delivery::new().await;
    let (run, _) = dispatched(&delivery).await;
    let scans = || delivery.faults.scans.load(Ordering::SeqCst);
    assert_eq!(scans(), 1);

    for _ in 0..2 {
        let (_, outcome) = delivery.look(run).await;
        assert!(transient(&outcome.result), "{:?}", outcome.result);
    }
    delivery.conclude(run, "success", &GREEN);
    let (_, outcome) = delivery.look(run).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(scans(), 1, "a pushed head was scanned again");
}

#[tokio::test]
async fn pr_open_denied_for_an_existing_pull_request_continues() {
    let delivery = Delivery::new().await;
    let (run, _) = dispatched(&delivery).await;
    delivery.conclude(run, "failure", &RED);
    delivery.look(run).await;
    let (_, outcome) = delivery.run_to(run, "ci_gate").await;
    assert_eq!(outcome.result, gate_failed("ci_failed"));

    *delivery.faults.miss_pull_request.lock().expect("fault") = true;
    let (_, outcome) = delivery.run_to(run, "ci").await;

    assert!(
        !*delivery.faults.miss_pull_request.lock().expect("fault"),
        "the step did not ask for the pull request"
    );
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_eq!(delivery.count_kind(run, "tool_denied").await, 0);
    assert_eq!(delivery.dispatches(run).len(), 2);
    assert_eq!(delivery.pushes(), 2);
    assert_eq!(delivery.pull_requests().len(), 1);
}

#[tokio::test]
async fn moved_repository_gets_its_own_push() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "ci").await;
    delivery.world.github.fail_next(Endpoint::Dispatch, 422);
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_eq!(delivery.pushes(), 1);
    let admin = PgDeliveryAdmin::new(delivery.world.db.app.clone(), delivery.world.clock.clone());
    admin
        .set_repository(
            &actor(),
            &delivery.world.slug,
            OTHER_REPO,
            "candidate-build.yml",
            None,
        )
        .await
        .expect("set the repository");

    delivery.look(run).await;

    assert_eq!(delivery.pushes(), 2);
    let pushed: Vec<String> = sqlx::query_scalar(
        "SELECT repository FROM olympus.tool_call \
         WHERE run_id = $1 AND operation = 'git_push' ORDER BY created_at, id",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the pushes");
    assert_eq!(pushed, [REPO, OTHER_REPO]);
}
