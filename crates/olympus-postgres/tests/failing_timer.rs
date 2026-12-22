//! One timer that cannot be fired must not stop the other due timers (rust-core AC-06).

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

use chrono::{Duration, Utc};
use olympus_domain::clock::Clock;
use olympus_postgres::workflow::timers::fire_due;
use olympus_testkit::{ManualClock, TestDb, fixtures::insert_ready_steps, new_id};
use uuid::Uuid;

#[tokio::test]
async fn failing_timer_is_skipped_and_later_timers_fire() {
    let db = TestDb::fresh().await;
    let clock = ManualClock::new(Utc::now());
    let steps = insert_ready_steps(&db, 2, clock.now()).await;
    let mut timers: Vec<Uuid> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        sqlx::query("UPDATE olympus.step SET status='blocked' WHERE id=$1")
            .bind(step.0)
            .execute(&db.admin)
            .await
            .expect("block the step");
        let id = new_id();
        sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) SELECT $1,project_id,run_id,id,'retry',$2,$3 FROM olympus.step WHERE id=$4")
            .bind(id)
            .bind(clock.now() + Duration::milliseconds(index as i64))
            .bind(clock.now())
            .bind(step.0)
            .execute(&db.admin)
            .await
            .expect("insert the timer");
        timers.push(id);
    }
    // Any change to the step of the earliest timer now fails in the database.
    sqlx::query("CREATE FUNCTION olympus.poisoned_step() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'poisoned step'; END $$")
        .execute(&db.admin)
        .await
        .expect("create the function");
    sqlx::query(&format!(
        "CREATE TRIGGER poisoned_step BEFORE UPDATE ON olympus.step FOR EACH ROW WHEN (OLD.id = '{}') EXECUTE FUNCTION olympus.poisoned_step()",
        steps[0].0
    ))
    .execute(&db.admin)
    .await
    .expect("create the trigger");
    clock.advance(Duration::milliseconds(2));

    let fired = fire_due(&db.app, &clock, 100)
        .await
        .expect("one failing timer must not fail the pass");

    let ids: Vec<Uuid> = fired.iter().map(|timer| timer.timer_id).collect();
    assert_eq!(ids, [timers[1]]);
    let state: String = sqlx::query_scalar("SELECT state::text FROM olympus.timer WHERE id=$1")
        .bind(timers[0])
        .fetch_one(&db.admin)
        .await
        .expect("read the timer");
    assert_eq!(state, "pending", "the failed timer is retried later");
}
