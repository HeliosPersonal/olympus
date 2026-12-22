use olympus_app::tasks::{TaskBoard, TaskError, TaskFilter, TaskOrder, TaskView};
use olympus_domain::{ids::TaskId, tasks::TaskState};

use crate::support::{Fx, filter};

fn ids(tasks: &[TaskView]) -> Vec<TaskId> {
    tasks.iter().map(|task| task.id).collect()
}

async fn list(fx: &Fx, filter: TaskFilter) -> Vec<TaskView> {
    fx.board
        .list(fx.project, &filter)
        .await
        .expect("list the tasks")
}

#[tokio::test]
async fn priority_then_manual_order() {
    let fx = Fx::new().await;
    let a = fx.queued("A", 3).await;
    let b = fx.queued("B", 1).await;
    let c = fx.briefed("C").await;
    fx.queue(c.id, 3, Some(a.id)).await.expect("queue before A");
    let backlog = list(&fx, filter(None, None, TaskOrder::Backlog)).await;
    assert_eq!(ids(&backlog), [b.id, c.id, a.id]);

    let draft = fx.briefed("Draft").await;
    for before in [draft.id, c.id] {
        let result = fx.queue(c.id, 3, Some(before)).await;
        assert!(
            matches!(&result, Err(TaskError::Validation(fields)) if fields.iter().any(|f| f.field == "before_task_id")),
            "{result:?}"
        );
    }
}

#[tokio::test]
async fn renumbering_when_no_gap() {
    let fx = Fx::new().await;
    let last = fx.queued("Last", 3).await;
    let mut expected = Vec::new();
    for index in 0..30 {
        let task = fx.briefed(&format!("Insert {index}")).await;
        fx.queue(task.id, 3, Some(last.id)).await.expect("insert");
        expected.push(task.id);
    }
    expected.push(last.id);
    let backlog = list(&fx, filter(None, None, TaskOrder::Backlog)).await;
    assert_eq!(ids(&backlog), expected);
    let positions: Vec<i64> = backlog
        .iter()
        .map(|task| task.queue_position.expect("a queued task has a position"))
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "{positions:?}"
    );
}

#[tokio::test]
async fn queue_position_after_started_task() {
    let fx = Fx::new().await;
    let first = fx.queued("First", 3).await;
    fx.start(&first, "first").await.expect("start");
    let second = fx.queued("Second", 3).await;
    assert_eq!(second.queue_position, Some(2000));
    assert_eq!(fx.view(first.id).await.queue_position, Some(1000));
    assert!(matches!(
        fx.queue(first.id, 1, None).await,
        Err(TaskError::InvalidState("started"))
    ));
}

#[tokio::test]
async fn list_filters_by_state_and_title() {
    let fx = Fx::new().await;
    let draft = fx.create("Login draft").await;
    let ready = fx.queued("Fix LOGIN page", 3).await;
    let failed = fx.queued("login is broken", 3).await;
    let run = fx.post_run(&failed, "failed").await;
    fx.set_run(run, "failed").await;
    let cancelling = fx.queued("Login cancelling", 3).await;
    let run = fx.post_run(&cancelling, "cancelling").await;
    fx.set_run(run, "cancelling").await;
    let other = fx.queued("Unrelated", 3).await;

    let backlog = list(&fx, filter(Some(TaskState::Backlog), None, TaskOrder::Key)).await;
    assert_eq!(ids(&backlog), [ready.id, other.id]);
    let found = list(&fx, filter(None, Some("login"), TaskOrder::Key)).await;
    assert_eq!(ids(&found), [draft.id, ready.id, failed.id, cancelling.id]);
    let by_key = list(&fx, filter(None, Some("t-5"), TaskOrder::Key)).await;
    assert_eq!(ids(&by_key), [other.id]);
    let both = list(
        &fx,
        filter(Some(TaskState::Backlog), Some("login"), TaskOrder::Key),
    )
    .await;
    assert_eq!(ids(&both), [ready.id]);
    let limited = TaskFilter {
        limit: 2,
        ..filter(None, None, TaskOrder::Key)
    };
    assert_eq!(ids(&list(&fx, limited).await), [draft.id, ready.id]);
    let limited = TaskFilter {
        limit: 1,
        ..filter(Some(TaskState::Backlog), None, TaskOrder::Key)
    };
    assert_eq!(ids(&list(&fx, limited).await), [ready.id]);
}

async fn next(fx: &Fx) -> Option<TaskView> {
    fx.board.next_ready(fx.project).await.expect("next task")
}

#[tokio::test]
async fn next_ready_in_priority_order() {
    let fx = Fx::new().await;
    fx.create("Draft").await;
    let cancelled = fx.queued("Cancelled", 1).await;
    fx.board
        .cancel(fx.project, cancelled.id, &fx.actor)
        .await
        .expect("cancel");
    let a = fx.queued("A", 3).await;
    let b = fx.queued("B", 1).await;
    let c = fx.briefed("C").await;
    // C goes ahead of A in manual order, so it also precedes B within priority 1.
    let c = fx.queue(c.id, 1, Some(a.id)).await.expect("queue before A");
    for (index, expected) in [c, b, a].iter().enumerate() {
        let task = next(&fx).await.expect("a startable task");
        assert_eq!(task.id, expected.id, "step {index}");
        fx.start(&task, &format!("next-{index}"))
            .await
            .expect("start");
    }
    assert!(next(&fx).await.is_none());
}
