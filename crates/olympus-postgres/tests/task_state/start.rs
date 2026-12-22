use futures::future::{join, join_all};
use olympus_app::{
    runs::StartRunError,
    tasks::{TaskBoard, TaskError},
};
use olympus_domain::{domain::status::RunStatus, tasks::TaskState};

use crate::support::Fx;

#[tokio::test]
async fn start_requires_queued_task() {
    let fx = Fx::new().await;
    let draft = fx.briefed("Draft").await;
    assert!(matches!(
        fx.start(&draft, "draft").await,
        Err(TaskError::InvalidState("draft"))
    ));
    assert_eq!(fx.count("run").await, 0);

    for status in ["failed", "succeeded"] {
        let task = fx.queued(status, 3).await;
        let run = fx.post_run(&task, &format!("post-{status}")).await;
        fx.set_run(run, status).await;
        let runs = fx.count("run").await;
        let result = fx.start(&task, &format!("start-{status}")).await;
        assert!(
            matches!(result, Err(TaskError::InvalidState("run_finished"))),
            "{result:?}"
        );
        assert_eq!(fx.count("run").await, runs);
    }

    let task = fx.queued("Ready", 3).await;
    let out = fx.start(&task, "ready").await.expect("start");
    assert!(!out.replayed);
    assert_eq!(out.run.task_id, task.id);
    assert_eq!(out.run.task_revision, task.revision);
    assert_eq!(out.run.workflow_key, "default");
    assert_eq!(out.run.status, RunStatus::Running);
    assert_eq!(out.steps.len(), 10);
    assert_eq!(fx.lifecycle(task.id).await, "started");
    assert_eq!(fx.view(task.id).await.state, TaskState::Running);
    let replay = fx.start(&task, "ready").await.expect("replay");
    assert!(replay.replayed);
    assert_eq!(replay.run.id, out.run.id);
    // A live run is reported before a stale revision.
    assert!(matches!(
        fx.board.start(fx.command(task.id, 99, "again")).await,
        Err(TaskError::RunActive { run_id }) if run_id == out.run.id
    ));
}

#[tokio::test]
async fn failed_start_changes_nothing() {
    let fx = Fx::new().await;
    let task = fx.queued("Stale", 3).await;
    assert!(matches!(
        fx.board.start(fx.command(task.id, 1, "stale")).await,
        Err(TaskError::StaleRevision { current: 2 })
    ));
    let mut invalid = fx.command(task.id, task.revision, "invalid");
    invalid.source_revision = "bad".into();
    assert!(matches!(
        fx.board.start(invalid).await,
        Err(TaskError::Start(StartRunError::Validation(_)))
    ));
    assert_eq!(fx.lifecycle(task.id).await, "queued");
    for table in ["run", "step", "request_key", "execution_history"] {
        assert_eq!(fx.count(table).await, 0, "{table}");
    }
}

#[tokio::test]
async fn concurrent_double_start() {
    let fx = Fx::new().await;
    let task = fx.queued("Twice", 3).await;
    let results = join_all((0..8).map(|index| {
        let key = if index % 2 == 0 {
            "same".to_owned()
        } else {
            format!("key-{index}")
        };
        fx.board.start(fx.command(task.id, task.revision, &key))
    }))
    .await;
    assert_eq!(fx.count("run").await, 1);
    let run: uuid::Uuid = sqlx::query_scalar("SELECT id FROM olympus.run")
        .fetch_one(&fx.db.admin)
        .await
        .expect("the run");
    let mut winners = 0;
    for result in results {
        match result {
            Ok(out) => {
                assert_eq!(out.run.id.0, run);
                winners += usize::from(!out.replayed);
            }
            Err(TaskError::RunActive { run_id }) => assert_eq!(run_id.0, run),
            Err(other) => panic!("unexpected refusal: {other:?}"),
        }
    }
    assert_eq!(winners, 1);
}

#[tokio::test]
async fn cancel_and_start_race() {
    let fx = Fx::new().await;
    for round in 0..5 {
        let task = fx.queued(&format!("Race {round}"), 3).await;
        let key = format!("race-{round}");
        let (started, cancelled) = join(
            fx.start(&task, &key),
            fx.board.cancel(fx.project, task.id, &fx.actor),
        )
        .await;
        let live: i64 = sqlx::query_scalar("SELECT count(*) FROM olympus.run WHERE task_id=$1 AND status IN ('running','blocked','cancelling')")
            .bind(task.id.0)
            .fetch_one(&fx.db.admin)
            .await
            .expect("count live runs");
        let lifecycle = fx.lifecycle(task.id).await;
        match (started, cancelled) {
            (Ok(out), Err(TaskError::RunActive { run_id })) => {
                assert_eq!(run_id, out.run.id);
                assert_eq!((lifecycle.as_str(), live), ("started", 1));
            }
            (Err(TaskError::TaskCancelled), Ok(_)) => {
                assert_eq!((lifecycle.as_str(), live), ("cancelled", 0));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}
