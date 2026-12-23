//! What ends a verdict, and what a crash or a second worker leaves behind.

use std::{pin::pin, time::Duration};

use olympus_app::verification::{CurrentVerdictError, VerifyError};
use olympus_domain::{
    evidence::{ExitKind, InvalidationReason, VerdictOutcome, VerdictRow, VerdictStatus},
    tools::OperationRole,
    workflow::roles::Role,
};
use serde_json::{Value, json};

use super::support::{Paired, actor, reference, report_ending, same, stop_at};

async fn status(paired: &Paired, verdict: &VerdictRow) -> VerdictStatus {
    paired
        .service()
        .reader()
        .status(verdict)
        .await
        .expect("read the status")
}

async fn current(paired: &Paired) -> Result<VerdictRow, CurrentVerdictError> {
    paired
        .service()
        .reader()
        .current_passing_verdict(
            paired.world.integration.project_id,
            paired.world.integration.run_id,
        )
        .await
}

async fn assert_invalid(paired: &Paired, verdict: &VerdictRow, reasons: &[InvalidationReason]) {
    let expected = VerdictStatus::Invalidated(reasons.to_vec());
    assert_eq!(status(paired, verdict).await, expected);
    let current = current(paired).await;
    assert!(
        matches!(&current, Err(CurrentVerdictError::Invalidated(found)) if found == reasons),
        "{current:?}"
    );
}

/// A new head of `role` ends the verdict, and the next one chains after it.
async fn new_head_invalidates(role: OperationRole, file: (&str, &str)) {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;
    assert_eq!(status(&paired, &first).await, VerdictStatus::Current);
    assert_eq!(current(&paired).await.expect("current"), first);

    let head = paired.world.work(role, &[file]).await;
    let changed = head.clone();
    let reason = match role {
        OperationRole::Developer => InvalidationReason::DeveloperShaChanged { current: changed },
        _ => InvalidationReason::QaShaChanged { current: changed },
    };
    assert_invalid(&paired, &first, &[reason]).await;

    let second = paired.passed().await;
    assert_eq!(
        second.parent_composed_sha.as_ref(),
        Some(&first.composed_commit_sha)
    );
    assert_eq!(
        paired.mirror_git(&["log", "-1", "--format=%P", &second.composed_commit_sha]),
        format!(
            "{} {} {}",
            first.composed_commit_sha, second.developer_sha, second.qa_sha
        )
    );
    assert_eq!(status(&paired, &second).await, VerdictStatus::Current);
    assert_eq!(current(&paired).await.expect("current"), second);
}

#[tokio::test]
async fn new_developer_head_invalidates() {
    new_head_invalidates(OperationRole::Developer, ("src/more.rs", "// more\n")).await;
}

#[tokio::test]
async fn new_qa_head_invalidates() {
    new_head_invalidates(OperationRole::Qa, ("tests/acceptance/more.rs", "// more\n")).await;
}

#[tokio::test]
async fn changed_criteria_invalidate() {
    let paired = Paired::new().await;
    let world = &paired.world;
    paired.both_work().await;
    let first = paired.passed().await;

    let revised = paired.revise_brief().await;
    assert_eq!(revised.revision, 2);
    assert_invalid(
        &paired,
        &first,
        &[InvalidationReason::CriteriaSuperseded {
            current_revision: 2,
        }],
    )
    .await;

    let stale = |refused: Result<VerdictRow, VerifyError>| {
        assert!(
            matches!(
                refused,
                Err(VerifyError::StaleCriteria {
                    current_revision: Some(2)
                })
            ),
            "{refused:?}"
        );
    };
    stale(paired.verify().await);
    stale(paired.verify().await);
    paired
        .repin(&world.developer, Role::Developer, &revised)
        .await;
    stale(paired.verify().await);
    assert_eq!(
        paired.finding_details().await,
        vec![("stale_criteria".to_owned(), json!({"current_revision": 2}))]
    );

    paired.repin(&world.qa, Role::Qa, &revised).await;
    let second = paired.passed().await;
    assert_eq!(second.brief_revision, 2);
    assert_eq!(second.analyst_brief_id, revised.id);
    assert_eq!(status(&paired, &second).await, VerdictStatus::Current);

    // The run of the other project has no brief.
    let refused = paired.service().verify_pair(&actor(), &world.foreign).await;
    assert!(
        matches!(
            refused,
            Err(VerifyError::StaleCriteria {
                current_revision: None
            })
        ),
        "{refused:?}"
    );
    let findings: Vec<(String, Value)> = paired
        .findings(world.foreign.run_id)
        .await
        .into_iter()
        .map(|finding| (finding.kind, finding.detail))
        .collect();
    assert_eq!(
        findings,
        vec![(
            "stale_criteria".to_owned(),
            json!({"current_revision": null})
        )]
    );
}

#[tokio::test]
async fn brief_changed_during_checks_is_stale() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let gate = paired.runner.block();
    let service = paired.service();
    let caller = actor();
    let mut running = pin!(service.verify_pair(&caller, &paired.world.integration));
    stop_at(&gate, &mut running).await;

    paired.revise_brief().await;
    gate.release();
    let refused = running.await;

    assert!(
        matches!(
            refused,
            Err(VerifyError::StaleCriteria {
                current_revision: Some(2)
            })
        ),
        "{refused:?}"
    );
    assert_eq!(
        paired.finding_details().await,
        vec![("stale_criteria".to_owned(), json!({"current_revision": 2}))]
    );
    assert_eq!(paired.rows().await, 0);
}

#[tokio::test]
async fn moved_verify_ref_invalidates() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;
    let reference = reference(first.run_id, &first.composed_commit_sha);
    let main = paired.world.main.clone();

    paired.mirror_git(&["update-ref", &reference, &main]);
    assert_invalid(
        &paired,
        &first,
        &[InvalidationReason::RefMoved {
            found: Some(main.clone()),
        }],
    )
    .await;
    paired.mirror_git(&["update-ref", "-d", &reference]);
    assert_invalid(
        &paired,
        &first,
        &[InvalidationReason::RefMoved { found: None }],
    )
    .await;

    // Reusing the verdict restores the ref.
    assert_eq!(paired.passed().await, first);
    assert_eq!(paired.pinned(&first), first.composed_commit_sha);
    assert_eq!(status(&paired, &first).await, VerdictStatus::Current);
    assert_eq!(paired.runner.runs(), 1);

    let mut altered = first.clone();
    altered.composed_tree_sha = "d".repeat(40);
    assert_eq!(
        status(&paired, &altered).await,
        VerdictStatus::Invalidated(vec![
            InvalidationReason::TreeChanged {
                recomputed: Some(first.composed_tree_sha.clone())
            },
            InvalidationReason::RefMoved {
                found: Some(first.composed_commit_sha.clone())
            },
        ])
    );
}

#[tokio::test]
async fn stale_green_run_is_denied() {
    let paired = Paired::new().await;
    let none = current(&paired).await;
    assert!(matches!(none, Err(CurrentVerdictError::None)), "{none:?}");
    paired.both_work().await;
    let green = paired.passed().await;

    let head = paired
        .world
        .work(OperationRole::Developer, &[("src/more.rs", "// more\n")])
        .await;
    assert_invalid(
        &paired,
        &green,
        &[InvalidationReason::DeveloperShaChanged { current: head }],
    )
    .await;

    paired
        .runner
        .answer(Ok(report_ending(ExitKind::TestFailed, 101)));
    let red = paired.passed().await;
    assert_eq!(red.outcome, VerdictOutcome::Fail);
    let found = current(&paired).await;
    assert!(
        matches!(&found, Err(CurrentVerdictError::Failed(row)) if same(row, &red)),
        "{found:?}"
    );
}

#[tokio::test]
async fn crash_before_insert_recomposes_the_same_commit() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let service = paired.service();
    let caller = actor();
    let claim = &paired.world.integration;

    // The process stops during the checks.
    let gate = paired.runner.block();
    {
        let mut running = pin!(service.verify_pair(&caller, claim));
        stop_at(&gate, &mut running).await;
    }
    paired.runner.unblock();
    let composed = paired.runner.seen()[0].commit_sha.clone();
    assert_eq!(
        paired.mirror_git(&["rev-parse", &reference(claim.run_id, &composed)]),
        composed
    );
    assert_eq!(paired.rows().await, 0);

    // And once more after the upload, before the insert.
    let gate = paired.ledger.pause_insert();
    {
        let mut running = pin!(service.verify_pair(&caller, claim));
        stop_at(&gate, &mut running).await;
    }
    assert_eq!(paired.rows().await, 0);

    let row = paired.passed().await;
    assert_eq!(row.composed_commit_sha, composed);
    let asked: Vec<String> = paired
        .runner
        .seen()
        .into_iter()
        .map(|seen| seen.commit_sha)
        .collect();
    assert_eq!(asked, vec![composed; 3], "the checks ran again");
    assert_eq!(paired.rows().await, 1);
}

#[tokio::test]
async fn verdict_is_reused_without_a_run() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;

    let second = paired.passed().await;

    assert_eq!(second, first);
    assert_eq!(paired.runner.runs(), 1);
    assert_eq!(paired.rows().await, 1);
}

#[tokio::test]
async fn stale_claim_writes_nothing() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let service = paired.service();
    let caller = actor();
    let claim = &paired.world.integration;
    let gate = paired.runner.block();
    let mut running = pin!(service.verify_pair(&caller, claim));
    stop_at(&gate, &mut running).await;

    paired.world.advance(601);
    gate.release();
    let refused = running.await;
    assert!(
        matches!(refused, Err(VerifyError::LeaseLost)),
        "{refused:?}"
    );

    // A finding is a write as well.
    paired.runner.unblock();
    paired
        .composition
        .conflict_on(vec!["src/lib.rs".to_owned()]);
    let refused = service.verify_pair(&caller, claim).await;
    assert!(
        matches!(refused, Err(VerifyError::LeaseLost)),
        "{refused:?}"
    );

    assert_eq!(paired.rows().await, 0);
    assert_eq!(paired.finding_details().await, Vec::new());
}

#[tokio::test]
async fn concurrent_verifications_keep_one_chain() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let (left, right) = (paired.service(), paired.service());
    let caller = actor();
    let claim = &paired.world.integration;

    // Both have found no verdict when either may insert.
    paired.runner.meet(2);
    let (one, two) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::join!(
            left.verify_pair(&caller, claim),
            right.verify_pair(&caller, claim)
        )
    })
    .await
    .expect("both verifications reach the checks");
    paired.runner.unblock();
    let first = one.expect("the first verification");
    assert_eq!(two.expect("the second verification"), first);
    assert_eq!(paired.runner.runs(), 2);
    assert_eq!(paired.rows().await, 1);

    // Two different pairs off the same parent: the slower one has to start again.
    let developer = OperationRole::Developer;
    paired
        .world
        .work(developer, &[("src/second.rs", "// second\n")])
        .await;
    let gate = paired.ledger.pause_insert();
    let mut slow = pin!(left.verify_pair(&caller, claim));
    stop_at(&gate, &mut slow).await;
    paired
        .world
        .work(developer, &[("src/third.rs", "// third\n")])
        .await;
    let winner = right.verify_pair(&caller, claim).await.expect("the winner");
    gate.release();
    let lost = slow.await;
    assert!(matches!(lost, Err(VerifyError::Raced)), "{lost:?}");
    assert_eq!(
        winner.parent_composed_sha.as_ref(),
        Some(&first.composed_commit_sha)
    );
    assert_eq!(paired.passed().await, winner);
    assert_eq!(paired.rows().await, 2);
}

#[tokio::test]
async fn late_verdict_of_old_inputs_does_not_hide_the_current_one() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let service = paired.service();
    let caller = actor();
    let claim = &paired.world.integration;

    // The old verification has read its heads and waits before it reads the chain.
    let gate = paired.ledger.pause_by_run();
    let mut old = pin!(service.verify_pair(&caller, claim));
    stop_at(&gate, &mut old).await;
    paired
        .world
        .work(OperationRole::Developer, &[("src/more.rs", "// more\n")])
        .await;
    let newer = paired.passed().await;
    gate.release();
    let older = old.await.expect("the old pair is verified too");

    assert_eq!(
        older.parent_composed_sha.as_ref(),
        Some(&newer.composed_commit_sha)
    );
    assert_ne!(older.developer_sha, newer.developer_sha);
    assert_eq!(paired.rows().await, 2);
    assert_eq!(current(&paired).await.expect("current"), newer);
}

#[tokio::test]
async fn crash_and_chain_hold_with_the_pinned_base() {
    let paired = Paired::new().await;
    // QA's history holds the developer's commit, so a base from history would differ.
    paired.work_on_top_of(Role::Developer).await;
    let service = paired.service();
    let caller = actor();
    let claim = &paired.world.integration;

    let gate = paired.runner.block();
    {
        let mut running = pin!(service.verify_pair(&caller, claim));
        stop_at(&gate, &mut running).await;
    }
    paired.runner.unblock();
    let first = paired.passed().await;
    assert_eq!(
        paired.runner.seen()[0].commit_sha,
        first.composed_commit_sha,
        "the retry composes the same commit"
    );
    paired.assert_both_contributions(&first);

    let head = paired
        .world
        .work(OperationRole::Developer, &[("src/more.rs", "// more\n")])
        .await;
    assert_invalid(
        &paired,
        &first,
        &[InvalidationReason::DeveloperShaChanged { current: head }],
    )
    .await;
    let second = paired.passed().await;
    assert_eq!(
        second.parent_composed_sha.as_ref(),
        Some(&first.composed_commit_sha)
    );
    paired.assert_both_contributions(&second);
    paired.mirror_git(&[
        "cat-file",
        "-e",
        &format!("{}:src/more.rs", second.composed_commit_sha),
    ]);
    assert_eq!(status(&paired, &second).await, VerdictStatus::Current);
    assert_eq!(current(&paired).await.expect("current"), second);
}
