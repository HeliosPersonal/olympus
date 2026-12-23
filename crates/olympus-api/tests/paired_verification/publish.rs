//! The composed head of a passing verdict on the integration branch of the run.

use olympus_app::{
    tools::CallEnd,
    verification::{Publication, PublishError},
};
use olympus_domain::{
    evidence::{ExitKind, InvalidationReason, VerdictOutcome, VerdictRow},
    ids::RunId,
    tools::{OperationRole, ToolDenied},
};
use olympus_testkit::github::Endpoint;
use uuid::Uuid;

use super::support::{Paired, REPO, actor, report_ending};

async fn publish(paired: &Paired, verdict: Uuid) -> Result<Publication, PublishError> {
    paired
        .service()
        .publish(&actor(), &paired.world.integration, verdict, REPO)
        .await
}

async fn published(paired: &Paired, verdict: &VerdictRow) -> Publication {
    publish(paired, verdict.id).await.expect("publish")
}

fn tip(paired: &Paired) -> Option<String> {
    paired
        .world
        .github
        .branch_tip(REPO, &paired.world.branch(OperationRole::Integration))
}

async fn calls(paired: &Paired) -> i64 {
    paired
        .world
        .count("SELECT count(*) FROM olympus.tool_call WHERE role = 'integration'")
        .await
}

async fn new_developer_work(paired: &Paired, path: &str) -> String {
    paired
        .world
        .work(OperationRole::Developer, &[(path, "// more\n")])
        .await
}

fn assert_succeeded(end: &CallEnd) {
    assert!(matches!(end, CallEnd::Succeeded { .. }), "{end:?}");
}

#[tokio::test]
async fn publish_pushes_the_composed_head() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;

    let publication = published(&paired, &first).await;
    assert_eq!(publication.state, "accepted");
    assert_eq!(
        publication.branch,
        paired.world.branch(OperationRole::Integration)
    );
    assert_eq!(publication.head_sha, first.composed_commit_sha);
    let request = paired.world.call(publication.call_id).await.request;
    assert_eq!(
        request["request_id"],
        format!("verify-push-{}", first.composed_commit_sha)
    );
    assert_succeeded(&paired.world.execute().await);
    assert_eq!(tip(&paired), Some(first.composed_commit_sha.clone()));

    // New work, a new verdict: the second push fast-forwards.
    new_developer_work(&paired, "src/more.rs").await;
    let second = paired.passed().await;
    let stale = publish(&paired, first.id).await;
    let reasons = match stale {
        Err(PublishError::Invalidated(reasons)) => reasons,
        other => panic!("a stale verdict was not refused: {other:?}"),
    };
    assert_eq!(
        reasons,
        vec![InvalidationReason::DeveloperShaChanged {
            current: second.developer_sha.clone()
        }]
    );
    published(&paired, &second).await;
    assert_succeeded(&paired.world.execute().await);
    assert_eq!(tip(&paired), Some(second.composed_commit_sha.clone()));
    let grants: i64 = paired
        .world
        .count("SELECT count(*) FROM olympus.tool_grant WHERE role = 'integration'")
        .await;
    assert_eq!(grants, 1, "one grant per attempt");

    // Another run of the same project, and an unknown verdict.
    let mut other_run = paired.world.integration.clone();
    other_run.run_id = RunId(Uuid::now_v7());
    let refused = paired
        .service()
        .publish(&actor(), &other_run, second.id, REPO)
        .await;
    assert!(
        matches!(refused, Err(PublishError::UnknownVerdict)),
        "{refused:?}"
    );
    let refused = publish(&paired, Uuid::now_v7()).await;
    assert!(
        matches!(refused, Err(PublishError::UnknownVerdict)),
        "{refused:?}"
    );

    new_developer_work(&paired, "src/broken.rs").await;
    paired
        .runner
        .answer(Ok(report_ending(ExitKind::TestFailed, 101)));
    let red = paired.passed().await;
    assert_eq!(red.outcome, VerdictOutcome::Fail);
    let refused = publish(&paired, red.id).await;
    assert!(
        matches!(refused, Err(PublishError::NotPassing)),
        "{refused:?}"
    );
    assert_eq!(calls(&paired).await, 2);
}

#[tokio::test]
async fn publish_is_idempotent() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let verdict = paired.passed().await;

    let first = published(&paired, &verdict).await;
    let again = published(&paired, &verdict).await;
    assert_eq!(
        (again.call_id, again.state.as_str()),
        (first.call_id, "accepted")
    );
    assert_succeeded(&paired.world.execute().await);
    let after = published(&paired, &verdict).await;
    assert_eq!(
        (after.call_id, after.state.as_str()),
        (first.call_id, "succeeded")
    );
    assert_eq!(calls(&paired).await, 1);
}

#[tokio::test]
async fn second_publish_waits_for_the_open_push() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let first = paired.passed().await;
    let publication = published(&paired, &first).await;
    new_developer_work(&paired, "src/more.rs").await;
    let second = paired.passed().await;

    let refused = publish(&paired, second.id).await;
    assert!(
        matches!(refused, Err(PublishError::PushInFlight)),
        "accepted: {refused:?}"
    );
    assert_eq!(calls(&paired).await, 1);

    // The first push is superseded, so running it denies and closes it.
    let end = paired.world.execute().await;
    assert!(matches!(end, CallEnd::Denied { .. }), "{end:?}");
    assert_eq!(paired.world.call(publication.call_id).await.state, "denied");

    // A lost response leaves the call performing, and that is open too.
    paired.world.github.lose_response(Endpoint::Push, 1);
    published(&paired, &second).await;
    let end = paired.world.execute().await;
    assert!(matches!(end, CallEnd::Unknown { .. }), "{end:?}");
    new_developer_work(&paired, "src/third.rs").await;
    let third = paired.passed().await;
    let refused = publish(&paired, third.id).await;
    assert!(
        matches!(refused, Err(PublishError::PushInFlight)),
        "performing: {refused:?}"
    );
    assert_eq!(calls(&paired).await, 2);
}

#[tokio::test]
async fn push_of_a_superseded_head_is_denied() {
    let paired = Paired::new().await;
    paired.both_work().await;
    let verdict = paired.passed().await;
    let publication = published(&paired, &verdict).await;

    new_developer_work(&paired, "src/more.rs").await;
    let end = paired.world.execute().await;

    assert!(
        matches!(
            end,
            CallEnd::Denied {
                denied: ToolDenied::HeadNotRecorded,
                ..
            }
        ),
        "{end:?}"
    );
    assert_eq!(
        paired
            .world
            .call(publication.call_id)
            .await
            .denial_reason
            .as_deref(),
        Some("head_not_recorded")
    );
    assert_eq!(tip(&paired), None);
}
