use futures::future::join_all;
use olympus_app::tasks::{TaskBoard, TaskError};
use olympus_domain::{
    ids::{ProjectId, TaskId},
    tasks::{Brief, TaskState},
};
use olympus_postgres::workflow::seed::create_project_with_default_workflow;
use olympus_testkit::{fixtures::insert_task, new_id};
use serde_json::json;

use crate::support::{Fx, brief};

async fn revisions(fx: &Fx, task: TaskId) -> Vec<(i32, String, String)> {
    sqlx::query_as("SELECT revision, title, edited_by FROM olympus.task_revision WHERE task_id=$1 ORDER BY revision")
        .bind(task.0)
        .fetch_all(&fx.db.admin)
        .await
        .expect("read the revisions")
}

#[tokio::test]
async fn draft_edit_and_queue_rules() {
    let fx = Fx::new().await;
    let who = fx.actor.as_history_string();
    let task = fx.create("Fix login").await;
    assert_eq!(task.task_key, "T-1");
    assert_eq!(task.revision, 1);
    assert_eq!(task.state, TaskState::Draft);
    assert_eq!(task.priority, 3);
    assert_eq!(task.queue_position, None);
    assert!(task.latest_run.is_none());
    assert_eq!(
        task.brief,
        json!({"schema_version":1,"expected_result":"","acceptance_criteria":[],"notes":""})
    );
    assert_eq!(
        revisions(&fx, task.id).await,
        [(1, "Fix login".into(), who.clone())]
    );

    let edit = |revision: i32, title: String, brief: Brief| {
        let (fx, id) = (&fx, task.id);
        async move {
            fx.board
                .edit(fx.project, id, revision, &title, brief, &fx.actor)
                .await
        }
    };
    let edited = edit(1, "Fix the login".into(), brief())
        .await
        .expect("edit");
    assert_eq!(edited.revision, 2);
    assert_eq!(edited.title, "Fix the login");
    assert_eq!(edited.brief, serde_json::to_value(brief()).unwrap());
    let rows = [
        (1, "Fix login".to_owned(), who.clone()),
        (2, "Fix the login".to_owned(), who),
    ];
    assert_eq!(revisions(&fx, task.id).await, rows);

    assert!(matches!(
        edit(1, "Stale".into(), brief()).await,
        Err(TaskError::StaleRevision { current: 2 })
    ));
    let too_many = Brief {
        acceptance_criteria: vec!["c".into(); 21],
        ..brief()
    };
    let long_item = Brief {
        acceptance_criteria: vec!["c".repeat(501)],
        ..brief()
    };
    let empty_item = Brief {
        acceptance_criteria: vec![String::new()],
        ..brief()
    };
    let long_result = Brief {
        expected_result: "r".repeat(4001),
        ..brief()
    };
    let long_notes = Brief {
        notes: "n".repeat(4001),
        ..brief()
    };
    let version = Brief {
        schema_version: 2,
        ..brief()
    };
    for (title, bad) in [
        ("t".repeat(201), brief()),
        ("   ".into(), brief()),
        ("t".into(), too_many),
        ("t".into(), long_item),
        ("t".into(), empty_item),
        ("t".into(), long_result),
        ("t".into(), long_notes),
        ("t".into(), version),
    ] {
        let result = edit(2, title, bad).await;
        assert!(
            matches!(result, Err(TaskError::Validation(_))),
            "{result:?}"
        );
    }
    assert_eq!(revisions(&fx, task.id).await, rows);
    assert!(matches!(
        fx.board
            .create(fx.project, &"t".repeat(201), &fx.actor)
            .await,
        Err(TaskError::Validation(_))
    ));
    fx.create(&"t".repeat(200)).await;

    let empty = fx.create("No brief yet").await;
    assert!(matches!(
        fx.queue(empty.id, 2, None).await,
        Err(TaskError::BriefIncomplete)
    ));
    assert_eq!(fx.view(empty.id).await.state, TaskState::Draft);
    let queued = fx.queue(task.id, 2, None).await.expect("queue");
    assert_eq!(queued.state, TaskState::Backlog);
    assert_eq!(queued.priority, 2);
    assert_eq!(queued.queue_position, Some(1000));

    let unknown = TaskId(new_id());
    assert!(
        fx.board
            .get(fx.project, unknown)
            .await
            .expect("read")
            .is_none()
    );
    assert!(matches!(
        fx.queue(unknown, 1, None).await,
        Err(TaskError::TaskNotFound)
    ));
    assert!(matches!(
        fx.board
            .create(ProjectId(new_id()), "Nowhere", &fx.actor)
            .await,
        Err(TaskError::ProjectNotFound)
    ));
}

#[tokio::test]
async fn task_keys_increment_per_project() {
    let fx = Fx::new().await;
    insert_task(&fx.db, fx.project, "T-1", "First").await;
    insert_task(&fx.db, fx.project, "T-2", "Second").await;
    assert_eq!(fx.create("Third").await.task_key, "T-3");

    let other = create_project_with_default_workflow(
        &fx.db.app,
        fx.clock.as_ref(),
        "other",
        "Other",
        &fx.actor,
    )
    .await
    .expect("seed another project");
    let task = fx
        .board
        .create(other, "First", &fx.actor)
        .await
        .expect("create");
    assert_eq!(task.task_key, "T-1");

    let created =
        join_all((0..10).map(|_| fx.board.create(fx.project, "Parallel", &fx.actor))).await;
    let mut keys: Vec<String> = created
        .into_iter()
        .map(|task| task.expect("concurrent create").task_key)
        .collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 10, "{keys:?}");
}
