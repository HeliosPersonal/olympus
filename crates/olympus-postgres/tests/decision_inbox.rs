//! Decision inbox view and `PgInbox` adapter: items derive from execution state at read time.

mod inbox_fixture;
#[path = "decision_inbox/sources.rs"]
mod sources;

use inbox_fixture::{
    all, at, custom_revision, default_revision, developer, filter, insert_run, insert_step,
    list_all, node, of_run, owner, paused_run, project, quota_run, waiting,
};
use olympus_app::inbox::DecisionInbox;
use olympus_app::reads::ProjectScope;
use olympus_domain::inbox::{InboxAction, InboxKind};
use olympus_platform::clock::SystemClock;
use olympus_postgres::inbox::{PgInbox, list_on};
use olympus_postgres::workflow::retry::resume_parked_run;
use olympus_postgres::workflow::signals::{NewSignal, SignalKind, record_signal};
use olympus_testkit::{TestDb, new_id};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn human_step_item_fields() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let default_run = insert_run(
        &db,
        new_id(),
        a,
        default_revision(&db, a).await,
        "running",
        None,
        at(8),
    )
    .await
    .0;
    let approval = insert_step(&db, a, default_run, waiting("approval", at(9))).await;
    let custom = insert_run(
        &db,
        new_id(),
        a,
        custom_revision(&db, a).await,
        "running",
        None,
        at(8),
    )
    .await;
    let ask = insert_step(&db, a, custom.0, waiting("ask", at(10))).await;
    let back = insert_step(&db, a, custom.0, waiting("back", at(11))).await;

    let page = list_all(&db).await;
    assert_eq!(page.total, 3);

    let item = node(&page, "approval");
    assert_eq!(item.id, format!("step:{}", approval.as_uuid()));
    assert_eq!(item.kind, InboxKind::ProductionApproval);
    assert_eq!(item.approval_scope.as_deref(), Some("production"));
    assert_eq!(item.reason.as_deref(), Some("approval"));
    assert_eq!(item.project_id, a);
    assert_eq!(item.project_slug, "inbox-a");
    assert_eq!(item.run_id, default_run);
    assert_eq!(item.step_id, Some(approval));
    assert_eq!(item.iteration, Some(0));
    assert_eq!(item.since, at(9));
    assert_eq!(item.deadline, None);
    assert_eq!(item.actions, vec![InboxAction::OpenPortalApproval]);
    assert_eq!(item.deep_link, format!("/#inbox/{}", item.id));
    assert!(!item.redacted);

    let item = node(&page, "ask");
    assert_eq!(item.id, format!("step:{}", ask.as_uuid()));
    assert_eq!(item.kind, InboxKind::HumanDecision);
    assert_eq!(item.approval_scope, None);
    assert_eq!(item.reason.as_deref(), Some("Clarify scope"));
    assert_eq!(item.run_id, custom.0);
    assert_eq!(item.step_id, Some(ask));
    assert_eq!(item.since, at(10));
    assert_eq!(item.deadline, None);
    assert_eq!(item.actions, vec![InboxAction::Decide]);
    assert_eq!(item.deep_link, format!("/#inbox/{}", item.id));

    let item = node(&page, "back");
    assert_eq!(item.id, format!("step:{}", back.as_uuid()));
    assert_eq!(item.kind, InboxKind::RollbackApproval);
    assert_eq!(item.approval_scope.as_deref(), Some("rollback"));
    assert_eq!(item.reason.as_deref(), Some("Roll back"));
    assert_eq!(item.step_id, Some(back));
    assert_eq!(item.since, at(11));
    assert_eq!(item.actions, vec![InboxAction::OpenPortalApproval]);
    assert_eq!(item.deep_link, format!("/#inbox/{}", item.id));
}

#[tokio::test]
async fn blocked_run_item_reasons() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let reasons = [
        "rework_limit_reached",
        "step_rejected",
        "paused_by_owner",
        "auth_expired",
        "unsupported_semantics_version",
    ];
    let actions = [
        vec![InboxAction::RerunStep, InboxAction::CancelRun],
        vec![InboxAction::RerunStep, InboxAction::CancelRun],
        vec![InboxAction::ResumeRun, InboxAction::CancelRun],
        vec![InboxAction::ResumeNow, InboxAction::CancelRun],
        vec![InboxAction::CancelRun],
    ];
    let mut runs = Vec::new();
    for (index, reason) in reasons.into_iter().enumerate() {
        let since = at(9 + index as u32);
        let (run, task) =
            insert_run(&db, new_id(), a, revision, "blocked", Some(reason), since).await;
        let step = match index {
            0 => Some(insert_step(&db, a, run, developer("blocked", None, since)).await),
            1 => Some(insert_step(&db, a, run, developer("rejected", None, since)).await),
            _ => None,
        };
        runs.push((run, task, step, since));
    }

    let page = list_all(&db).await;
    assert_eq!(page.total, 5);
    for (index, (run, task, step, since)) in runs.iter().enumerate() {
        let item = of_run(&page, *run);
        assert_eq!(item.id, format!("run:{}", run.as_uuid()));
        assert_eq!(item.kind, InboxKind::BlockedRun, "{}", reasons[index]);
        assert_eq!(item.reason.as_deref(), Some(reasons[index]));
        assert_eq!(item.actions, actions[index], "{}", reasons[index]);
        assert_eq!(item.step_id, *step, "{}", reasons[index]);
        assert_eq!(item.task_id, task.id);
        assert_eq!(item.task_key, task.task_key);
        assert_eq!(item.since, *since);
        assert_eq!(item.deadline, None);
        assert_eq!(item.deep_link, format!("/#inbox/{}", item.id));
    }
}

#[tokio::test]
async fn quota_parked_item_has_deadline() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let due = at(15);
    let timed = quota_run(&db, a, revision, at(9), Some(due)).await;
    let untimed = quota_run(&db, a, revision, at(10), None).await;

    let page = list_all(&db).await;
    assert_eq!(page.total, 2);
    for ((run, step), deadline) in [(timed, Some(due)), (untimed, None)] {
        let item = of_run(&page, run);
        assert_eq!(item.id, format!("run:{}", run.as_uuid()));
        assert_eq!(item.kind, InboxKind::QuotaParked);
        assert_eq!(item.reason.as_deref(), Some("quota_exhausted"));
        assert_eq!(
            item.actions,
            vec![InboxAction::ResumeNow, InboxAction::CancelRun]
        );
        assert_eq!(item.deadline, deadline);
        assert_eq!(item.step_id, Some(step));
    }
}

#[tokio::test]
async fn settled_states_give_no_item() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    for status in ["running", "succeeded", "failed", "cancelled"] {
        insert_run(&db, new_id(), a, revision, status, None, at(8)).await;
    }
    let (cancelled, _) = insert_run(&db, new_id(), a, revision, "cancelled", None, at(8)).await;
    insert_step(&db, a, cancelled, waiting("approval", at(9))).await;

    let page = list_all(&db).await;
    assert_eq!(page.total, 0);
    assert!(page.items.is_empty());
}

#[tokio::test]
async fn resolving_step_removes_item_in_same_transaction() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let (run, _) = insert_run(&db, new_id(), a, revision, "running", None, at(8)).await;
    let step = insert_step(&db, a, run, waiting("approval", at(9))).await;
    let inbox = PgInbox::new(db.app.clone());

    let mut tx = db.app.begin().await.expect("begin");
    let before = list_on(&mut tx, &ProjectScope::All, &all())
        .await
        .expect("list in tx");
    assert_eq!(before.total, 1);
    sqlx::query("UPDATE olympus.step SET status='succeeded', finished_at=now(), updated_at=now() WHERE id=$1")
        .bind(step.as_uuid())
        .execute(&mut *tx)
        .await
        .expect("settle the step");
    let inside = list_on(&mut tx, &ProjectScope::All, &all())
        .await
        .expect("list in tx");
    assert_eq!(inside.total, 0);
    let outside = inbox
        .list(&ProjectScope::All, &all())
        .await
        .expect("list outside");
    assert_eq!(outside.total, 1);
    tx.commit().await.expect("commit");

    assert_eq!(list_all(&db).await.total, 0);
}

#[tokio::test]
async fn resolving_via_signal_removes_item() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let (run, _) = insert_run(&db, new_id(), a, revision, "running", None, at(8)).await;
    insert_step(&db, a, run, waiting("approval", at(9))).await;
    assert_eq!(list_all(&db).await.total, 1);

    record_signal(
        &db.app,
        &SystemClock,
        NewSignal {
            project_id: a,
            run_id: run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: "decision".into(),
            kind: SignalKind::Approval,
            source: owner(),
            payload: json!({"decision":"approved","subject":{}}),
        },
    )
    .await
    .expect("record the decision");

    assert_eq!(list_all(&db).await.total, 0);
}

#[tokio::test]
async fn run_resume_removes_parked_item() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let revision = default_revision(&db, a).await;
    let (run, _) = quota_run(&db, a, revision, at(9), Some(at(15))).await;
    assert_eq!(list_all(&db).await.total, 1);

    resume_parked_run(&db.app, &SystemClock, run, &owner())
        .await
        .expect("resume the parked run");

    assert_eq!(list_all(&db).await.total, 0);
}

#[tokio::test]
async fn inbox_has_no_storage() {
    let db = TestDb::fresh().await;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_name::text, table_type::text FROM information_schema.tables WHERE table_schema = 'olympus' AND table_name LIKE '%inbox%'",
    )
    .fetch_all(&db.admin)
    .await
    .expect("read the catalog");
    assert_eq!(
        rows,
        vec![("decision_inbox_item".to_string(), "VIEW".to_string())]
    );
}

#[tokio::test]
async fn filter_by_kind_and_project_and_limit() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let b = project(&db, "inbox-b").await;
    let (rev_a, rev_b) = (
        default_revision(&db, a).await,
        default_revision(&db, b).await,
    );
    let (run_a, _) = insert_run(&db, new_id(), a, rev_a, "running", None, at(8)).await;
    insert_step(&db, a, run_a, waiting("approval", at(9))).await;
    quota_run(&db, a, rev_a, at(10), None).await;
    insert_run(
        &db,
        new_id(),
        a,
        rev_a,
        "blocked",
        Some("paused_by_owner"),
        at(11),
    )
    .await;
    let (run_b, _) = insert_run(&db, new_id(), b, rev_b, "running", None, at(8)).await;
    insert_step(&db, b, run_b, waiting("approval", at(12))).await;
    quota_run(&db, b, rev_b, at(13), None).await;
    let inbox = PgInbox::new(db.app.clone());

    assert_eq!(list_all(&db).await.total, 5);

    let by_kind = filter(
        vec![InboxKind::ProductionApproval, InboxKind::QuotaParked],
        None,
        100,
    );
    let page = inbox
        .list(&ProjectScope::All, &by_kind)
        .await
        .expect("list by kind");
    assert_eq!(page.total, 4);
    assert_eq!(page.items.len(), 4);
    assert!(page.items.iter().all(|item| matches!(
        item.kind,
        InboxKind::ProductionApproval | InboxKind::QuotaParked
    )));

    let by_project = filter(Vec::new(), Some(a), 100);
    let page = inbox
        .list(&ProjectScope::All, &by_project)
        .await
        .expect("list by project");
    assert_eq!(page.total, 3);
    assert!(page.items.iter().all(|item| item.project_id == a));

    let limited = filter(Vec::new(), None, 1);
    let page = inbox
        .list(&ProjectScope::All, &limited)
        .await
        .expect("list limited");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.total, 5);
}

#[tokio::test]
async fn items_ordered_by_since_then_id() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    // Equal `since` on the two early runs. Their ids differ at the first digit, so the
    // expected order does not depend on the database collation. The inserts are not in id order.
    let early_a = Uuid::from_u128(0x1111_1111_1111_1111_1111_1111_1111_1111);
    let early_b = Uuid::from_u128(0x2222_2222_2222_2222_2222_2222_2222_2222);
    let late = Uuid::from_u128(0x3333_3333_3333_3333_3333_3333_3333_3333);
    paused_run(&db, late, a, 10).await;
    paused_run(&db, early_b, a, 9).await;
    paused_run(&db, early_a, a, 9).await;

    let page = list_all(&db).await;
    let ids: Vec<String> = page.items.iter().map(|item| item.id.clone()).collect();
    assert_eq!(ids, [early_a, early_b, late].map(|id| format!("run:{id}")));
}

#[tokio::test]
async fn scope_only_limits_projects() {
    let db = TestDb::fresh().await;
    let a = project(&db, "inbox-a").await;
    let b = project(&db, "inbox-b").await;
    let run_a = paused_run(&db, new_id(), a, 9).await;
    let run_b = paused_run(&db, new_id(), b, 9).await;
    let inbox = PgInbox::new(db.app.clone());
    let only_a = ProjectScope::Only(vec![a]);
    let item_a = format!("run:{}", run_a.as_uuid());
    let item_b = format!("run:{}", run_b.as_uuid());

    let page = inbox.list(&only_a, &all()).await.expect("list scoped");
    assert_eq!(page.total, 1);
    assert!(page.items.iter().all(|item| item.project_id == a));

    let none = inbox
        .list(&ProjectScope::Only(Vec::new()), &all())
        .await
        .expect("list empty scope");
    assert_eq!(none.total, 0);
    assert!(none.items.is_empty());

    assert!(
        inbox
            .get(&only_a, &item_a)
            .await
            .expect("get own")
            .is_some()
    );
    assert!(
        inbox
            .get(&only_a, &item_b)
            .await
            .expect("get other")
            .is_none()
    );
    assert!(
        inbox
            .get(&ProjectScope::All, &item_b)
            .await
            .expect("get all")
            .is_some()
    );
    let absent = format!("run:{}", new_id());
    assert!(
        inbox
            .get(&ProjectScope::All, &absent)
            .await
            .expect("get absent")
            .is_none()
    );
}
