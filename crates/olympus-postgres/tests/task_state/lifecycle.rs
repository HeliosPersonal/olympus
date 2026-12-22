use olympus_app::{
    execution::WorkQueue,
    tasks::{RunCancel, TaskBoard, TaskError},
};
use olympus_domain::{
    ids::{ProjectId, RunId, TaskId},
    storage::claims::ClaimConfig,
    tasks::{Brief, TaskState},
};
use olympus_postgres::PgExecution;
use olympus_testkit::new_id;
use serde_json::{Value, json};

use crate::support::{Fx, brief};

#[tokio::test]
async fn cancel_run_and_task_rules() {
    let fx = Fx::new().await;
    let task = fx.queued("Cancel me", 1).await;
    let run = fx.start(&task, "first").await.expect("start").run.id;
    let cancel_task = || fx.board.cancel(fx.project, task.id, &fx.actor);
    let cancel_run = |run: RunId, reason: &'static str| {
        let fx = &fx;
        async move {
            fx.board
                .cancel_run(fx.project, run, reason, &fx.actor)
                .await
        }
    };
    assert!(matches!(
        cancel_task().await,
        Err(TaskError::RunActive { run_id }) if run_id == run
    ));
    assert!(matches!(
        cancel_run(run, "").await,
        Err(TaskError::InvalidReason)
    ));
    assert!(matches!(
        fx.board
            .cancel_run(fx.project, run, &"r".repeat(501), &fx.actor)
            .await,
        Err(TaskError::InvalidReason)
    ));
    assert!(matches!(
        cancel_run(RunId(new_id()), "stop").await,
        Err(TaskError::RunNotFound)
    ));
    assert!(matches!(
        fx.board
            .cancel_run(ProjectId(new_id()), run, "stop", &fx.actor)
            .await,
        Err(TaskError::RunNotFound)
    ));

    // A claimed step keeps the run `cancelling`.
    PgExecution::new(fx.db.app.clone(), fx.clock.clone())
        .claim_next("worker", &ClaimConfig::default())
        .await
        .expect("claim")
        .expect("the first step is ready");
    assert!(matches!(
        cancel_run(run, "stop").await,
        Ok(RunCancel::Requested { cancelling: true })
    ));
    assert!(matches!(
        cancel_run(run, "stop").await,
        Ok(RunCancel::AlreadyRequested)
    ));
    assert!(matches!(
        cancel_task().await,
        Err(TaskError::RunActive { .. })
    ));
    fx.set_run(run, "cancelled").await;
    assert!(matches!(
        cancel_run(run, "stop").await,
        Err(TaskError::AlreadyTerminal)
    ));

    fx.clock.advance(chrono::Duration::seconds(1));
    let second = fx.start(&task, "second").await.expect("start again").run.id;
    assert_ne!(second, run);
    assert!(matches!(
        cancel_run(second, "stop").await,
        Ok(RunCancel::Requested { cancelling: false })
    ));

    let cancelled = cancel_task().await.expect("cancel the task");
    assert_eq!(cancelled.state, TaskState::Cancelled);
    assert_eq!(cancelled.queue_position, None);
    let stamped: bool =
        sqlx::query_scalar("SELECT cancelled_at = $2 FROM olympus.task WHERE id=$1")
            .bind(task.id.0)
            .bind(olympus_domain::clock::Clock::now(fx.clock.as_ref()))
            .fetch_one(&fx.db.admin)
            .await
            .expect("read the cancellation time");
    assert!(stamped);
    assert!(matches!(cancel_task().await, Err(TaskError::TaskCancelled)));
}

#[tokio::test]
async fn cancelled_task_refuses_edit_and_queue() {
    let fx = Fx::new().await;
    let task = fx.create("Dropped").await;
    fx.board
        .cancel(fx.project, task.id, &fx.actor)
        .await
        .expect("cancel");
    for (revision, title, brief) in [
        (1, "Valid".to_owned(), brief()),
        (7, "Stale".to_owned(), brief()),
        (1, "t".repeat(201), brief()),
        (
            1,
            "Empty".to_owned(),
            Brief {
                expected_result: String::new(),
                acceptance_criteria: vec![],
                ..brief()
            },
        ),
    ] {
        assert!(matches!(
            fx.board
                .edit(fx.project, task.id, revision, &title, brief, &fx.actor)
                .await,
            Err(TaskError::TaskCancelled)
        ));
    }
    for priority in [1, 9] {
        assert!(matches!(
            fx.queue(task.id, priority, Some(TaskId(new_id()))).await,
            Err(TaskError::TaskCancelled)
        ));
    }
    assert!(matches!(
        fx.start(&task, "cancelled").await,
        Err(TaskError::TaskCancelled)
    ));
    assert_eq!(fx.view(task.id).await.revision, 1);
}

async fn audited(fx: &Fx) -> Vec<(uuid::Uuid, String, Value)> {
    sqlx::query_as("SELECT project_id, actor, payload FROM olympus.audit_event WHERE event_name='task.lifecycle.changed' ORDER BY seq")
        .fetch_all(&fx.db.admin)
        .await
        .expect("read the audit events")
}

#[tokio::test]
async fn lifecycle_changes_are_audited() {
    let fx = Fx::new().await;
    let task = fx.create("Audited").await;
    let edited = fx
        .board
        .edit(fx.project, task.id, 1, "Audited", brief(), &fx.actor)
        .await
        .expect("edit");
    fx.queue(task.id, 2, None).await.expect("queue");
    fx.queue(task.id, 1, None).await.expect("requeue");
    assert!(
        fx.board
            .start(fx.command(task.id, 1, "stale"))
            .await
            .is_err()
    );
    let run = fx.start(&edited, "go").await.expect("start").run.id;
    assert!(fx.start(&edited, "go").await.expect("replay").replayed);
    assert!(fx.queue(task.id, 1, None).await.is_err());
    assert!(
        fx.board
            .cancel(fx.project, task.id, &fx.actor)
            .await
            .is_err()
    );
    fx.board
        .cancel_run(fx.project, run, "stop", &fx.actor)
        .await
        .expect("cancel the run");
    fx.board
        .cancel(fx.project, task.id, &fx.actor)
        .await
        .expect("cancel the task");
    assert!(
        fx.board
            .cancel(fx.project, task.id, &fx.actor)
            .await
            .is_err()
    );

    let expected: Vec<_> = [
        (json!(null), "draft", "create"),
        (json!("draft"), "queued", "queue"),
        (json!("queued"), "started", "start"),
        (json!("started"), "cancelled", "cancel"),
    ]
    .into_iter()
    .map(|(from, to, cause)| {
        (
            fx.project.0,
            fx.actor.as_history_string(),
            json!({"schema_version":1,"task_id":task.id,"from":from,"to":to,"cause":cause}),
        )
    })
    .collect();
    assert_eq!(audited(&fx).await, expected);
}
