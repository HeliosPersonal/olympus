//! Guarantees of migration 1200 and the slug race of project registration.

use std::sync::Arc;

use futures::future::join;
use olympus_app::projects::ProjectRegistry;
use olympus_postgres::PgProjectRegistry;
use olympus_testkit::{ManualClock, TestDb, fixtures, new_id};

use crate::support::Fx;

fn violated(result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>) -> (String, String) {
    let error = result.expect_err("the database refuses the row");
    let error = error.as_database_error().expect("a database error");
    (
        error.code().expect("a code").into_owned(),
        error.constraint().unwrap_or_default().to_owned(),
    )
}

#[tokio::test]
async fn migration_backfills_the_current_revision() {
    let db = TestDb::upgraded_from(1110).await;
    let project = fixtures::insert_project(&db, "upgrade").await;
    let task = new_id();
    sqlx::query("INSERT INTO olympus.task (id,project_id,task_key,revision,title,brief,created_at,updated_at) VALUES ($1,$2,'T-1',3,'Old task','{\"notes\":\"kept\"}','2026-01-01','2026-02-02')")
        .bind(task)
        .bind(project.0)
        .execute(&db.admin)
        .await
        .expect("insert a task before the upgrade");
    db.apply_remaining().await;
    let rows: Vec<(uuid::Uuid, i32, String, serde_json::Value, String, bool)> = sqlx::query_as("SELECT r.project_id, r.revision, r.title, r.brief, r.edited_by, r.edited_at = t.updated_at FROM olympus.task_revision r JOIN olympus.task t ON t.id=r.task_id WHERE r.task_id=$1")
        .bind(task)
        .fetch_all(&db.admin)
        .await
        .expect("read the backfill");
    assert_eq!(
        rows,
        [(
            project.0,
            3,
            "Old task".into(),
            serde_json::json!({"notes":"kept"}),
            "migration".into(),
            true
        )]
    );
}

#[tokio::test]
async fn database_refuses_a_second_live_run_and_bad_queue_rows() {
    let fx = Fx::new().await;
    let task = fx.create("Guarded").await;
    fx.post_run(&task, "first").await;
    for status in ["running", "blocked", "cancelling"] {
        let result = sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) SELECT $1,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,$2::olympus.run_status,created_by,created_at,updated_at FROM olympus.run LIMIT 1")
            .bind(new_id())
            .bind(status)
            .execute(&fx.db.admin)
            .await;
        assert_eq!(
            violated(result),
            ("23505".into(), "run_task_id_active_key".into()),
            "{status}"
        );
    }
    for set in [
        "lifecycle='queued', queue_position=NULL",
        "lifecycle='draft', queue_position=1",
        "lifecycle='cancelled', queue_position=1",
    ] {
        let result = sqlx::query(&format!("UPDATE olympus.task SET {set} WHERE id=$1"))
            .bind(task.id.0)
            .execute(&fx.db.admin)
            .await;
        assert_eq!(violated(result).0, "23514", "{set}");
    }
}

#[tokio::test]
async fn register_reads_back_a_slug_taken_meanwhile() {
    let db = TestDb::fresh().await;
    let registry = PgProjectRegistry::new(
        db.app.clone(),
        Arc::new(ManualClock::new(chrono::Utc::now())),
    );
    let actor = crate::stranded::owner();
    let winner = new_id();
    let mut other = db.admin.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO olympus.project (id,slug,name,created_at) VALUES ($1,'raced','Winner',now())",
    )
    .bind(winner)
    .execute(&mut *other)
    .await
    .expect("insert the winning project");
    // The registration cannot see the uncommitted row, so its insert waits on the slug.
    let commit_once_blocked = async {
        for _ in 0..100_000 {
            let blocked: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock')")
                .fetch_one(&db.admin)
                .await
                .expect("read the activity");
            if blocked {
                break;
            }
        }
        other.commit().await.expect("commit the winner");
    };
    let (result, ()) = join(
        registry.register("raced", "Loser", &actor),
        commit_once_blocked,
    )
    .await;
    let (id, created) = result.expect("the existing project");
    assert_eq!((id.0, created), (winner, false));
}
