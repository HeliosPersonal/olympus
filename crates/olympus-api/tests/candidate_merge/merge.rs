//! The `merge` step: what it merges, what it waits for and what stops it.

use olympus_app::delivery::{DeliverySettings, ports::DeliveryAdmin};
use olympus_domain::workflow::{roles::Role, step_result::StepResult};
use olympus_postgres::delivery::PgDeliveryAdmin;
use olympus_testkit::github::Endpoint;
use serde_json::json;
use std::time::Duration;

use crate::{
    common::{
        add_finding, assert_blocked, assert_deferred, assert_one_build, at_merge, candidates, next,
        pull_number, set_checks, step_id,
    },
    flow::{blamed, gate_failed, oracle},
    support::{Delivery, REPO, Run, actor},
};

/// From a merged pull request: one build, one pair, and the run goes on to `approval`.
async fn builds_and_pairs(delivery: &Delivery, run: Run) {
    let merged = delivery.main_tip();
    let (claim, outcome) = next(delivery, run, "candidate").await;
    assert_deferred(delivery, &claim, &outcome, "candidate_pending").await;
    assert_one_build(delivery, run, claim.iteration, &merged);
    delivery.record_build(run, &merged).await;
    let (_, outcome) = next(delivery, run, "candidate").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_one_build(delivery, run, claim.iteration, &merged);
    assert_eq!(delivery.pairs(run).await, 1);
    assert_eq!(delivery.claim(run).await.node_key, "approval");
}

/// The step waits for the owner and sends nothing. After the owner's merge it succeeds and the
/// candidate follows.
async fn waits_for_the_owner(delivery: &Delivery, run: Run, claim: &olympus_app::execution::Claim) {
    let outcome = delivery.step_as_dispatched(claim).await;
    assert_deferred(delivery, claim, &outcome, "owner_merge_pending").await;
    assert_eq!(delivery.merge_calls(), []);
    assert_eq!(delivery.main_tip(), delivery.world.main);
    let (claim, outcome) = next(delivery, run, "merge").await;
    assert_deferred(delivery, &claim, &outcome, "owner_merge_pending").await;

    delivery.world.github.merge(REPO, pull_number(delivery));
    let (_, outcome) = next(delivery, run, "merge").await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.merge_calls(), []);
    builds_and_pairs(delivery, run).await;
}

#[tokio::test]
async fn verified_head_is_merged_built_and_paired() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let verdict = delivery.verdict(run).await;
    let tree: String = sqlx::query_scalar(
        "SELECT composed_tree_sha FROM olympus.verification_verdict WHERE id = $1",
    )
    .bind(verdict.id)
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the verified tree");
    let tokens = delivery.world.github.token_requests().len();

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    let merged = delivery.main_tip();
    assert_ne!(merged, delivery.world.main);
    assert_eq!(
        outcome.detail,
        json!({"merged_sha": merged, "merged_tree_sha": tree})
    );
    let calls = delivery.merge_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(
        calls[0].body,
        json!({"sha": verdict.composed, "merge_method": "squash"})
    );
    let asked = delivery.world.github.token_requests().split_off(tokens);
    assert!(
        asked.iter().any(|request| request["permissions"]
            == json!({"contents": "write", "pull_requests": "write"})),
        "{asked:?}"
    );

    // The step waits before the candidate exists, and succeeds once the build recorded it.
    let (claim, outcome) = next(&delivery, run, "candidate").await;
    assert_deferred(&delivery, &claim, &outcome, "candidate_pending").await;
    assert_one_build(&delivery, run, claim.iteration, &merged);
    assert_eq!(delivery.pairs(run).await, 0);
    delivery.record_build(run, &merged).await;
    let (_, outcome) = next(&delivery, run, "candidate").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    let candidate: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM olympus.release_candidate WHERE run_id = $1")
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("one candidate");
    assert_eq!(
        outcome.detail,
        json!({"merged_sha": merged, "candidate_id": candidate})
    );
    assert_eq!(delivery.merge_calls().len(), 1);
    assert_one_build(&delivery, run, claim.iteration, &merged);
    assert_eq!(delivery.pairs(run).await, 1);

    // A merge never approves a release.
    assert_eq!(delivery.claim(run).await.node_key, "approval");
    let released = delivery
        .world
        .count(
            "SELECT (SELECT count(*) FROM olympus.approval) \
             + (SELECT count(*) FROM olympus.operation WHERE kind = 'deploy')",
        )
        .await;
    assert_eq!(released, 0);
    assert_eq!(delivery.run_state(run).await.0, "running");
}

#[tokio::test]
async fn moved_head_blocks_before_merge() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let branch = delivery.integration_branch(run).await;
    delivery.world.github.commit_on(REPO, &branch, "late.txt");

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "head_moved").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn moved_base_blocks_before_merge() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let moved = delivery.world.github.commit_on(REPO, "main", "other.txt");

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "base_moved").await;
    assert_eq!(delivery.merge_calls(), []);
    assert_eq!(delivery.main_tip(), moved);
}

#[tokio::test]
async fn pending_checks_defer_then_time_out() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    set_checks(&delivery, run, &[("in_progress", None)]).await;

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_deferred(&delivery, &claim, &outcome, "merge_pending").await;
    // No check run at all is not a success either.
    set_checks(&delivery, run, &[]).await;
    let (claim, outcome) = next(&delivery, run, "merge").await;
    assert_deferred(&delivery, &claim, &outcome, "merge_pending").await;

    delivery.world.advance(1801);
    let (_, outcome) = next(&delivery, run, "merge").await;

    assert_blocked(&delivery, run, &outcome, "merge_timeout").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn failed_checks_block() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    set_checks(
        &delivery,
        run,
        &[
            ("completed", Some("success")),
            ("completed", Some("failure")),
        ],
    )
    .await;

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "checks_failed").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn finding_of_current_verdict_blocks() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let review = step_id(&delivery, run, "oracle_review").await;
    add_finding(&delivery, run, Some(review)).await;

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "merge_blocked_finding").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn finding_without_a_step_blocks() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    add_finding(&delivery, run, None).await;

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "merge_blocked_finding").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn finding_of_superseded_verdict_does_not_block() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    delivery.cluster.script(
        Role::Oracle,
        oracle(
            vec![blamed("logic_defect", "blocking", Some("developer"))],
            None,
        ),
    );
    let (_, outcome) = delivery.run_to(run, "gate_implementation").await;
    assert_eq!(outcome.result, gate_failed("developer"));
    // The next verdict is later than the finding.
    delivery.world.advance(1);
    let claim = delivery.claim_step(run, "merge").await;
    assert_eq!(delivery.verdicts(run).await.len(), 2);
    assert_eq!(delivery.count_kind(run, "logic_defect").await, 1);
    // Olympus's own waits and refusals judge no code.
    let ci = step_id(&delivery, run, "ci").await;
    add_finding(&delivery, run, Some(ci)).await;
    add_finding(&delivery, run, Some(claim.step_id.as_uuid())).await;
    delivery.enable_auto_merge().await;

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.merge_calls().len(), 1);
}

#[tokio::test]
async fn protected_path_waits_for_owner() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    sqlx::query(
        "UPDATE olympus.pull_request SET flagged_paths = ARRAY['tools/deployment/build.py'] \
         WHERE run_id = $1",
    )
    .bind(run.id.as_uuid())
    .execute(&delivery.world.db.admin)
    .await
    .expect("flag a protected path");

    waits_for_the_owner(&delivery, run, &claim).await;
}

#[tokio::test]
async fn disabled_project_resumes_after_owner_merge() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, false).await;

    waits_for_the_owner(&delivery, run, &claim).await;
}

/// The protected paths were checked for another head, so nothing is known about this one.
#[tokio::test]
async fn paths_flagged_for_another_head_wait_for_owner() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    sqlx::query(
        "UPDATE olympus.pull_request SET flagged_head_sha = repeat('0', 40) WHERE run_id = $1",
    )
    .bind(run.id.as_uuid())
    .execute(&delivery.world.db.admin)
    .await
    .expect("flag another head");

    waits_for_the_owner(&delivery, run, &claim).await;
}

#[tokio::test]
async fn requested_changes_wait_for_owner() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    let number = pull_number(&delivery);
    let github = &delivery.world.github;
    github.add_review(REPO, number, "alice", "CHANGES_REQUESTED");
    github.add_review(REPO, number, "bob", "APPROVED");

    waits_for_the_owner(&delivery, run, &claim).await;
}

#[tokio::test]
async fn owner_wait_times_out() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, false).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(&delivery, &claim, &outcome, "owner_merge_pending").await;

    delivery.world.advance(604_801);
    let (_, outcome) = next(&delivery, run, "merge").await;

    assert_blocked(&delivery, run, &outcome, "owner_merge_timeout").await;
    assert_eq!(delivery.merge_calls(), []);
    assert_eq!(delivery.builds(run), []);
}

#[tokio::test]
async fn owner_wait_beyond_the_run_budget_still_resumes() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, false).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(&delivery, &claim, &outcome, "owner_merge_pending").await;

    // The run budget is 14 400 seconds.
    delivery.world.advance(14_500);
    let (claim, outcome) = next(&delivery, run, "merge").await;
    assert_deferred(&delivery, &claim, &outcome, "owner_merge_pending").await;
    delivery.world.github.merge(REPO, pull_number(&delivery));
    let (_, outcome) = next(&delivery, run, "merge").await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    builds_and_pairs(&delivery, run).await;
}

#[tokio::test]
async fn closed_pull_request_blocks() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    delivery
        .world
        .github
        .close_pull(REPO, pull_number(&delivery));

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "pull_request_closed").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn different_merged_tree_blocks_without_candidate() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, false).await;
    let outcome = delivery.step_as_dispatched(&claim).await;
    assert_deferred(&delivery, &claim, &outcome, "owner_merge_pending").await;
    // The owner merges after someone else moved `main`: the tree is not the verified one.
    delivery.world.github.commit_on(REPO, "main", "other.txt");
    delivery.world.github.merge(REPO, pull_number(&delivery));

    let (_, outcome) = next(&delivery, run, "merge").await;

    assert_blocked(&delivery, run, &outcome, "merged_tree_mismatch").await;
    let merged = delivery.main_tip();
    let findings = delivery.findings(run).await;
    let detail = &findings
        .iter()
        .find(|found| found.kind == "merged_tree_mismatch")
        .expect("the finding")
        .detail;
    assert_eq!(detail["merged_sha"], json!(merged));
    let verified: String = sqlx::query_scalar(
        "SELECT composed_tree_sha FROM olympus.verification_verdict WHERE run_id = $1",
    )
    .bind(run.id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the verified tree");
    assert_eq!(detail["verified_tree_sha"], json!(verified));
    assert_ne!(detail["merged_tree_sha"], json!(verified));
    assert_eq!(delivery.builds(run), []);
    assert_eq!(candidates(&delivery, run).await, 0);
    delivery.assert_nothing_to_claim(run).await;
}

#[tokio::test]
async fn lost_merge_response_is_read_before_any_write() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    delivery.world.github.lose_response(Endpoint::PrMerge, 1);

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_deferred(&delivery, &claim, &outcome, "merge_pending").await;
    assert_ne!(delivery.main_tip(), delivery.world.main);
    let (_, outcome) = next(&delivery, run, "merge").await;
    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.merge_calls().len(), 1);
}

#[tokio::test]
async fn stale_verdict_blocks() {
    let delivery = Delivery::new().await;
    let (run, claim) = at_merge(&delivery, true).await;
    delivery.move_developer_head(run).await;

    let outcome = delivery.step_as_dispatched(&claim).await;

    assert_blocked(&delivery, run, &outcome, "verdict_not_current").await;
    assert_eq!(delivery.merge_calls(), []);
}

#[tokio::test]
async fn automatic_merge_is_off_by_default() {
    let delivery = Delivery::new().await;
    let stored = || async {
        sqlx::query_scalar::<_, bool>("SELECT auto_merge FROM olympus.project_repository")
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("the repository")
    };
    assert!(!stored().await);
    PgDeliveryAdmin::new(delivery.world.db.app.clone(), delivery.world.clock.clone())
        .set_repository(
            &actor(),
            &delivery.world.slug,
            REPO,
            "candidate-build.yml",
            None,
        )
        .await
        .expect("set the repository again");
    assert!(!stored().await);
    let settings = DeliverySettings::default();
    assert_eq!(
        (
            settings.merge_timeout,
            settings.owner_merge_timeout,
            settings.candidate_timeout
        ),
        (
            Duration::from_secs(1800),
            Duration::from_secs(604_800),
            Duration::from_secs(3600)
        )
    );
}
