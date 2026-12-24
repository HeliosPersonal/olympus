//! Decision inbox sources: which steps and timers project into items, and the earliest retry deadline.

mod inbox_fixture;

use chrono::{DateTime, Utc};
use inbox_fixture::{
    Step, at, default_revision, developer, insert_run, insert_step, list_all, node, project,
    waiting,
};
use olympus_domain::ids::{ProjectId, RunId, StepId};
use olympus_domain::inbox::InboxKind;
use olympus_testkit::{TestDb, new_id};

/// A timer row with an explicit kind and state, on the given step.
async fn timer(
    db: &TestDb,
    project: ProjectId,
    run: RunId,
    step: StepId,
    kind: &str,
    state: &str,
    due: DateTime<Utc>,
) {
    sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,state,due_at,created_at) VALUES ($1,$2,$3,$4,$5::olympus.timer_kind,$6::olympus.timer_state,$7,$7)")
        .bind(new_id())
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(step.as_uuid())
        .bind(kind)
        .bind(state)
        .bind(due)
        .execute(&db.admin)
        .await
        .expect("insert timer");
}

#[tokio::test]
async fn waiting_wait_step_gives_no_item() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let (run, _) = insert_run(&db, new_id(), a, revision, "running", None, at(8)).await;
    let pause = Step {
        node: "pause",
        kind: "wait",
        status: "waiting",
        reason: None,
        wait: Some(at(9)),
        at: at(9),
    };
    insert_step(&db, a, run, pause).await;
    let settled = Step {
        node: "settled",
        kind: "human",
        status: "succeeded",
        reason: None,
        wait: Some(at(9)),
        at: at(9),
    };
    insert_step(&db, a, run, settled).await;
    // A waiting approval in another run proves the same setup does produce an item.
    let (other, _) = insert_run(&db, new_id(), a, revision, "running", None, at(8)).await;
    insert_step(&db, a, other, waiting("approval", at(10))).await;

    let page = list_all(&db).await;
    assert_eq!(page.total, 1, "only the waiting human step is an item");
    assert_eq!(node(&page, "approval").kind, InboxKind::ProductionApproval);
}

#[tokio::test]
async fn blocked_run_with_waiting_approval_gives_two_items() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let (run, _) = insert_run(
        &db,
        new_id(),
        a,
        revision,
        "blocked",
        Some("rework_limit_reached"),
        at(8),
    )
    .await;
    let blocked_step = insert_step(&db, a, run, developer("blocked", None, at(8))).await;
    let approval = insert_step(&db, a, run, waiting("approval", at(9))).await;

    let page = list_all(&db).await;
    assert_eq!(page.total, 2);
    let mut ids: Vec<String> = page.items.iter().map(|item| item.id.clone()).collect();
    ids.sort();
    let mut expected = vec![
        format!("run:{}", run.as_uuid()),
        format!("step:{}", approval.as_uuid()),
    ];
    expected.sort();
    assert_eq!(ids, expected);

    let decision = node(&page, "approval");
    assert_eq!(decision.kind, InboxKind::ProductionApproval);
    assert_eq!(decision.run_id, run);
    let blocked = page
        .items
        .iter()
        .find(|item| item.id == format!("run:{}", run.as_uuid()))
        .expect("blocked run item");
    assert_eq!(blocked.kind, InboxKind::BlockedRun);
    assert_eq!(blocked.step_id, Some(blocked_step));
}

#[tokio::test]
async fn deadline_is_earliest_pending_retry() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let (run, _) = insert_run(
        &db,
        new_id(),
        a,
        revision,
        "blocked",
        Some("paused_by_owner"),
        at(8),
    )
    .await;
    let developer_step = insert_step(&db, a, run, developer("blocked", None, at(8))).await;
    let qa = Step {
        node: "qa",
        kind: "agent",
        status: "blocked",
        reason: None,
        wait: None,
        at: at(8),
    };
    let qa_step = insert_step(&db, a, run, qa).await;
    // Fired and non-retry timers are earlier than the answer, so they must not count.
    timer(&db, a, run, developer_step, "retry", "fired", at(10)).await;
    timer(&db, a, run, developer_step, "wake", "pending", at(11)).await;
    // Two pending retries on different steps: the earliest one is the deadline.
    timer(&db, a, run, developer_step, "retry", "pending", at(15)).await;
    timer(&db, a, run, qa_step, "retry", "pending", at(13)).await;

    let page = list_all(&db).await;
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].deadline, Some(at(13)));
}
