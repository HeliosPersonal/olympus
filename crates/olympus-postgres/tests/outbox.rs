//! The outbox over execution state (owner-channel T3, AC-03).

use std::{future::Future, sync::Arc, time::Duration as StdDuration};

use chrono::{DateTime, Duration, Utc};
use olympus_app::owner_channel::{OutboxProjector, OwnerOutbox};
use olympus_domain::{
    clock::Clock,
    ids::MemberId,
    owner_channel::{BindingState, DeliveryResult, SentRef},
};
use olympus_platform::clock::SystemClock;
use olympus_postgres::outbox::PgOutbox;
use olympus_testkit::{
    ManualClock, TestDb,
    owner_channel::{insert_binding, insert_owner, timeless_preferences},
    telegram::seed,
};
use sqlx::Row;
use uuid::Uuid;

const CHAT: i64 = 424_242;

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(StdDuration::from_secs(30), work)
        .await
        .expect("deadline of 30 s exceeded")
}

struct World {
    db: TestDb,
    clock: Arc<ManualClock>,
    owner: MemberId,
    outbox: PgOutbox,
}

#[derive(Debug)]
struct Row_ {
    kind: String,
    priority: String,
    state: String,
    dedupe_key: String,
    decision_key: Option<String>,
    resolved: bool,
    attempts: i32,
    created_at: DateTime<Utc>,
    due_at: DateTime<Utc>,
    available_at: DateTime<Utc>,
}

async fn setup() -> World {
    let db = TestDb::fresh().await;
    let now = SystemClock.now().timestamp_micros();
    let clock = Arc::new(ManualClock::new(
        DateTime::from_timestamp_micros(now).expect("current time"),
    ));
    let owner = insert_owner(&db, "owner-sub").await;
    timeless_preferences(&db, owner).await;
    let outbox = PgOutbox::new(db.app.clone(), clock.clone());
    World {
        db,
        clock,
        owner,
        outbox,
    }
}

impl World {
    async fn bind(&self) {
        seed::bind(&self.db, self.owner, CHAT, self.clock.now()).await;
    }

    async fn waiting_step(&self) -> (seed::Run, Uuid) {
        let project = seed::project(&self.db, &self.clock).await;
        let at = self.clock.now();
        let run = seed::run(&self.db, project, "Ask me", "running", None, at).await;
        let step = seed::step(&self.db, &run, "ask", "human", "waiting", at).await;
        (run, step)
    }

    async fn project(&self) -> usize {
        within(self.outbox.project()).await.expect("project")
    }

    async fn rows(&self) -> Vec<Row_> {
        within(
            sqlx::query("SELECT kind, priority, state, dedupe_key, decision_key, resolved_at IS NOT NULL, attempts, created_at, due_at, available_at FROM olympus.outbox ORDER BY dedupe_key")
                .fetch_all(&self.db.admin),
        )
        .await
        .expect("outbox rows")
        .iter()
        .map(|r| Row_ {
            kind: r.get(0),
            priority: r.get(1),
            state: r.get(2),
            dedupe_key: r.get(3),
            decision_key: r.get(4),
            resolved: r.get(5),
            attempts: r.get(6),
            created_at: r.get(7),
            due_at: r.get(8),
            available_at: r.get(9),
        })
        .collect()
    }
}

#[tokio::test]
async fn project_is_idempotent() {
    let world = setup().await;
    world.bind().await;
    world.waiting_step().await;
    let project = seed::project(&world.db, &world.clock).await;
    let at = world.clock.now();
    seed::run(&world.db, project, "Done", "succeeded", None, at).await;
    assert_eq!(world.project().await, 2);
    assert_eq!(world.project().await, 0);
    assert_eq!(world.rows().await.len(), 2);
}

#[tokio::test]
async fn each_state_maps_to_one_kind() {
    let world = setup().await;
    world.bind().await;
    let db = &world.db;
    let at = world.clock.now();
    let project = seed::project(db, &world.clock).await;

    // (kind, priority, key without the uuid suffix of an open decision, decision_key)
    let mut expected: Vec<(&str, &str, String, Option<String>)> = Vec::new();
    let mut open = |kind, priority, item: String| {
        expected.push((kind, priority, format!("{kind}:{item}:"), Some(item)));
    };
    for (node, kind) in [
        ("ask", "decision_needed"),
        ("prod", "production_decision"),
        ("back", "rollback_decision"),
    ] {
        let run = seed::run(db, project, node, "running", None, at).await;
        let step = seed::step(db, &run, node, "human", "waiting", at).await;
        open(kind, "high", format!("step:{step}"));
    }
    let blocked = seed::run(db, project, "Blocked", "blocked", Some("gate_failed"), at).await;
    open("run_blocked", "high", format!("run:{}", blocked.id));
    let parked = seed::run(
        db,
        project,
        "Parked",
        "blocked",
        Some("quota_exhausted"),
        at,
    )
    .await;
    let step = seed::step(db, &parked, "developer", "agent", "blocked", at).await;
    let due = at + Duration::hours(2);
    seed::retry_timer(db, &parked, step, due).await;
    open("quota_parked", "low", format!("run:{}", parked.id));
    seed::run(
        db,
        project,
        "Paused",
        "blocked",
        Some("paused_by_owner"),
        at,
    )
    .await;

    let failed = seed::run(db, project, "Failed", "failed", None, at).await;
    let finished = seed::run(db, project, "Finished", "succeeded", None, at).await;
    let checked = seed::run(db, project, "Checked", "running", None, at).await;
    let ci = seed::failed_ci(db, &checked, "note", at).await;
    let pr = seed::pull_request(
        db,
        &checked,
        7,
        "https://github.example/acme/app/pull/7",
        at,
    )
    .await;
    for (kind, priority, id) in [
        ("run_failed", "high", failed.id),
        ("task_finished", "low", finished.id),
        ("ci_failed", "low", ci),
        ("pull_request_opened", "low", pr),
    ] {
        expected.push((kind, priority, format!("{kind}:{id}"), None));
    }

    assert_eq!(world.project().await, expected.len());
    let rows = world.rows().await;
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for (kind, priority, key, decision_key) in expected {
        let row = rows
            .iter()
            .find(|r| r.kind == kind)
            .unwrap_or_else(|| panic!("no {kind} row in {rows:?}"));
        assert_eq!(row.priority, priority, "{kind}");
        assert_eq!(row.state, "pending", "{kind}");
        assert_eq!(row.decision_key, decision_key, "{kind}");
        if decision_key.is_some() {
            let suffix = row.dedupe_key.strip_prefix(&key).expect(&row.dedupe_key);
            Uuid::parse_str(suffix).expect("uuid suffix");
        } else {
            assert_eq!(row.dedupe_key, key);
        }
    }
}

#[tokio::test]
async fn resolution_before_send_suppresses() {
    let world = setup().await;
    world.bind().await;
    let (run, step) = world.waiting_step().await;
    assert_eq!(world.project().await, 1);
    seed::approve(&world.db, &run, step, world.clock.now()).await;
    assert_eq!(
        world.project().await,
        0,
        "no resolution for an unsent message"
    );
    let rows = world.rows().await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].state, "suppressed");
    assert!(rows[0].resolved);
    assert!(
        within(world.outbox.claim(10, 30_000))
            .await
            .expect("claim")
            .is_empty()
    );
}

#[tokio::test]
async fn unbound_owner_has_no_rows_and_revoke_suppresses() {
    let world = setup().await;
    world.waiting_step().await;
    assert_eq!(world.project().await, 0);
    assert!(world.rows().await.is_empty());
    world.bind().await;
    assert_eq!(world.project().await, 1);
    within(
        sqlx::query("UPDATE olympus.telegram_binding SET state = 'revoked', revoked_at = now(), revoked_by = 'fixture'")
            .execute(&world.db.admin),
    )
    .await
    .expect("revoke");
    assert!(
        within(world.outbox.claim(10, 30_000))
            .await
            .expect("claim")
            .is_empty()
    );
    let rows = world.rows().await;
    assert_eq!(rows[0].state, "suppressed");
    assert!(rows[0].resolved);
}

#[tokio::test]
async fn retry_keeps_due_at() {
    let world = setup().await;
    world.bind().await;
    world.waiting_step().await;
    world.project().await;
    let claimed = within(world.outbox.claim(10, 30_000)).await.expect("claim");
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].chat_id, CHAT);
    let before = world.rows().await.remove(0);
    assert_eq!(before.due_at, before.created_at);
    let report = world
        .outbox
        .report(claimed[0].id, DeliveryResult::Retry { retry_after_s: 30 });
    within(report).await.expect("report");
    let after = world.rows().await.remove(0);
    assert_eq!(after.due_at, before.due_at);
    assert_eq!(
        after.available_at,
        world.clock.now() + Duration::seconds(30)
    );
    assert_eq!(after.attempts, 1);
    assert_eq!(after.state, "pending");
    assert!(
        within(world.outbox.claim(10, 30_000))
            .await
            .expect("claim")
            .is_empty()
    );
    world.clock.advance(Duration::seconds(30));
    assert_eq!(
        within(world.outbox.claim(10, 30_000))
            .await
            .expect("claim")
            .len(),
        1
    );
}

fn delivered_to(chat_id: i64, message_id: i64) -> DeliveryResult {
    DeliveryResult::Delivered {
        sent: vec![SentRef {
            op_index: 0,
            chat_id,
            message_id,
        }],
    }
}

#[tokio::test]
async fn resolution_under_an_expired_claim_is_not_suppressed() {
    let world = setup().await;
    world.bind().await;
    let (run, step) = world.waiting_step().await;
    world.project().await;
    let claimed = within(world.outbox.claim(10, 30_000)).await.expect("claim");
    // The gateway is still sending when the lease runs out and the decision is taken.
    world.clock.advance(Duration::seconds(31));
    seed::approve(&world.db, &run, step, world.clock.now()).await;
    world.project().await;
    let row = world.rows().await;
    let row = row
        .iter()
        .find(|r| r.kind == "decision_needed")
        .expect("row");
    assert_eq!(row.state, "pending", "a claimed row may still be delivered");

    within(world.outbox.report(claimed[0].id, delivered_to(CHAT, 11)))
        .await
        .expect("report");
    world.project().await;
    let next = within(world.outbox.claim(10, 30_000)).await.expect("claim");
    assert_eq!(next.len(), 1, "the resolution edit");
    assert_eq!(next[0].edit_message_ids, [11]);
}

#[tokio::test]
async fn new_binding_gets_the_waiting_decisions_again() {
    const NEW_CHAT: i64 = 515_151;
    let world = setup().await;
    world.bind().await;
    let (_, sent) = world.waiting_step().await;
    world.project().await;
    let claimed = within(world.outbox.claim(10, 30_000)).await.expect("claim");
    within(world.outbox.report(claimed[0].id, delivered_to(CHAT, 11)))
        .await
        .expect("report");
    let (_, refused) = world.waiting_step().await;
    world.project().await;
    for _ in 0..10 {
        world.clock.advance(Duration::seconds(300));
        let claimed = within(world.outbox.claim(10, 30_000)).await.expect("claim");
        let error = "http_400".to_owned();
        within(
            world
                .outbox
                .report(claimed[0].id, DeliveryResult::Failed { error }),
        )
        .await
        .expect("report");
    }
    assert!(world.rows().await.iter().any(|r| r.state == "failed"));

    within(
        sqlx::query("UPDATE olympus.telegram_binding SET state = 'revoked', revoked_at = now(), revoked_by = 'fixture'")
            .execute(&world.db.admin),
    )
    .await
    .expect("revoke");
    world.clock.advance(Duration::seconds(60));
    insert_binding(
        &world.db,
        world.owner,
        NEW_CHAT,
        NEW_CHAT,
        BindingState::Active,
    )
    .await;
    within(
        sqlx::query("UPDATE olympus.telegram_binding SET confirmed_at = $1 WHERE state = 'active'")
            .bind(world.clock.now())
            .execute(&world.db.admin),
    )
    .await
    .expect("confirm");

    world.project().await;
    let claimed = within(world.outbox.claim(10, 30_000)).await.expect("claim");
    let mut items: Vec<String> = claimed
        .iter()
        .inspect(|c| assert_eq!(c.chat_id, NEW_CHAT))
        .filter_map(|c| c.notice.item_id.clone())
        .collect();
    items.sort();
    let mut expected = vec![format!("step:{sent}"), format!("step:{refused}")];
    expected.sort();
    assert_eq!(items, expected);
}
