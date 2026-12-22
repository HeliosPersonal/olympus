use std::sync::Arc;

use olympus_app::{
    projects::{ProjectError, ProjectRegistry},
    tasks::{TaskBoard, TaskOrder, TaskView},
};
use olympus_domain::{
    domain::status::RunStatus,
    tasks::{TaskLifecycle, TaskState, derive},
};
use olympus_postgres::PgProjectRegistry;
use olympus_testkit::{ManualClock, TestDb};

use crate::support::{Fx, brief, filter};

async fn check(
    fx: &Fx,
    task: &TaskView,
    lifecycle: TaskLifecycle,
    run: Option<RunStatus>,
    approval: bool,
    expected: TaskState,
) {
    let view = fx.view(task.id).await;
    assert_eq!(view.state, expected, "{}", task.title);
    assert_eq!(
        view.state,
        derive(lifecycle, run, approval),
        "{}",
        task.title
    );
    assert_eq!(
        view.latest_run.map(|latest| latest.status),
        run,
        "{}",
        task.title
    );
}

async fn run_in(fx: &Fx, title: &str, status: &str) -> TaskView {
    let task = fx.queued(title, 3).await;
    let run = fx.post_run(&task, title).await;
    fx.set_run(run, status).await;
    task
}

async fn wait_for_approval(fx: &Fx, title: &str) {
    sqlx::query("UPDATE olympus.step SET status='waiting' WHERE node_key='approval' AND run_id IN (SELECT r.id FROM olympus.run r JOIN olympus.task t ON t.id=r.task_id WHERE t.title=$1)")
        .bind(title)
        .execute(&fx.db.admin)
        .await
        .expect("wait for approval");
}

#[tokio::test]
async fn loaded_state_matches_derive() {
    use RunStatus as R;
    use TaskLifecycle as L;
    use TaskState as S;
    let fx = Fx::new().await;
    let draft = fx.create("draft").await;
    check(&fx, &draft, L::Draft, None, false, S::Draft).await;
    let queued = fx.queued("queued", 3).await;
    check(&fx, &queued, L::Queued, None, false, S::Backlog).await;
    for (status, run, state) in [
        ("running", R::Running, S::Running),
        ("cancelling", R::Cancelling, S::Running),
        ("blocked", R::Blocked, S::Blocked),
        ("failed", R::Failed, S::Blocked),
        ("succeeded", R::Succeeded, S::Done),
        ("cancelled", R::Cancelled, S::Backlog),
    ] {
        let task = run_in(&fx, status, status).await;
        check(&fx, &task, L::Queued, Some(run), false, state).await;
    }

    let release = run_in(&fx, "release", "running").await;
    wait_for_approval(&fx, "release").await;
    check(
        &fx,
        &release,
        L::Queued,
        Some(R::Running),
        true,
        S::ReadyForRelease,
    )
    .await;

    let dropped = fx.briefed("draft with a cancelled run").await;
    let run = fx.post_run(&dropped, "dropped").await;
    check(&fx, &dropped, L::Draft, Some(R::Running), false, S::Running).await;
    fx.set_run(run, "cancelled").await;
    check(&fx, &dropped, L::Draft, Some(R::Cancelled), false, S::Draft).await;

    // The latest run decides.
    let again = run_in(&fx, "again", "cancelled").await;
    let second = fx.post_run(&again, "again-2").await;
    check(&fx, &again, L::Queued, Some(R::Running), false, S::Running).await;
    let latest = fx.view(again.id).await.latest_run.expect("a latest run");
    assert_eq!(latest.id, second);
    assert_eq!(latest.workflow_revision, 1);

    let cancelled = fx.create("cancelled task").await;
    fx.board
        .cancel(fx.project, cancelled.id, &fx.actor)
        .await
        .expect("cancel");
    check(&fx, &cancelled, L::Cancelled, None, false, S::Cancelled).await;

    // Only an approval of production scope makes a run ready for release.
    let mut graph = olympus_postgres::workflow::graph::WorkflowGraph::default_graph();
    for node in graph.nodes.iter_mut().filter(|node| node.key == "approval") {
        node.config = serde_json::json!({"approval_scope":"rollback"});
    }
    olympus_postgres::workflow::revisions::publish_revision(
        &fx.db.app,
        fx.clock.as_ref(),
        fx.project,
        "default",
        &graph,
        &fx.actor,
    )
    .await
    .expect("publish a rollback approval");
    let rollback = run_in(&fx, "rollback", "running").await;
    wait_for_approval(&fx, "rollback").await;
    check(
        &fx,
        &rollback,
        L::Queued,
        Some(R::Running),
        false,
        S::Running,
    )
    .await;
}

#[tokio::test]
async fn task_state_never_writes_run() {
    let fx = Fx::new().await;
    let task = run_in(&fx, "watched", "running").await;
    wait_for_approval(&fx, "watched").await;
    let runs = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT string_agg(to_jsonb(r)::text, ',' ORDER BY id) FROM olympus.run r",
        )
        .fetch_one(&fx.db.admin)
        .await
        .expect("read the runs")
    };
    let before = runs().await;
    fx.view(task.id).await;
    fx.board
        .list(fx.project, &filter(None, None, TaskOrder::Backlog))
        .await
        .expect("list");
    fx.board.next_ready(fx.project).await.expect("next");
    fx.board
        .edit(
            fx.project,
            task.id,
            task.revision,
            "watched",
            brief(),
            &fx.actor,
        )
        .await
        .expect("edit");
    fx.queue(task.id, 1, None).await.expect("requeue");
    assert_eq!(runs().await, before);
}

#[tokio::test]
async fn edit_during_run_keeps_snapshot() {
    let fx = Fx::new().await;
    let task = fx.create("Before").await;
    let run = fx.post_run(&task, "snapshot").await;
    let pinned = || async {
        sqlx::query_as::<_, (i32, serde_json::Value)>(
            "SELECT task_revision, task_snapshot FROM olympus.run WHERE id=$1",
        )
        .bind(run.0)
        .fetch_one(&fx.db.admin)
        .await
        .expect("read the run")
    };
    let before = pinned().await;
    assert_eq!(before.0, 1);
    let mut revision = task.revision;
    for title in ["During", "Again"] {
        revision = fx
            .board
            .edit(fx.project, task.id, revision, title, brief(), &fx.actor)
            .await
            .expect("edit during the run")
            .revision;
    }
    assert_eq!(pinned().await, before);
    let view = fx.view(task.id).await;
    assert_eq!((view.revision, view.title.as_str()), (3, "Again"));
}

#[tokio::test]
async fn register_rejects_bad_slug_and_name() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(chrono::Utc::now()));
    let registry = PgProjectRegistry::new(db.app.clone(), clock);
    let actor = crate::stranded::owner();
    let long_slug = "s".repeat(64);
    for slug in ["", "Bad", "-lead", "under_score", long_slug.as_str()] {
        let result = registry.register(slug, "Name", &actor).await;
        assert!(
            matches!(result, Err(ProjectError::InvalidSlug)),
            "{slug}: {result:?}"
        );
    }
    let long_name = "n".repeat(201);
    for name in ["", "   ", long_name.as_str()] {
        let result = registry.register("good", name, &actor).await;
        assert!(
            matches!(result, Err(ProjectError::InvalidName)),
            "{name}: {result:?}"
        );
    }
    for table in ["project", "workflow_revision", "audit_event"] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&db.admin)
            .await
            .expect("count rows");
        assert_eq!(count, 0, "{table}");
    }
}
