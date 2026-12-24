//! Digest, reminders, quiet hours, locale and preferences.

use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use chrono::Duration;
use olympus_app::owner_channel::{Claimed, OutboxProjector, OwnerOutbox, RunUsage};
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId},
    owner_channel::{
        CommandReply, Locale, Notice, NoticeKind, PauseAllOutcome, render_command, render_notice,
    },
    redact::Redactor,
};
use olympus_postgres::outbox::{NewOutbox, PgOutbox, enqueue};
use olympus_testkit::{
    owner_channel::{insert_observer, session_for},
    telegram::seed,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::*;

const MORNING: &str = "2027-01-15T08:00:00Z";

fn outbox(world: &World) -> PgOutbox {
    PgOutbox::new(world.db.app.clone(), world.clock.clone())
}

async fn project(outbox: &PgOutbox) {
    within(outbox.project()).await.expect("project");
}

async fn claim(outbox: &PgOutbox) -> Vec<Claimed> {
    within(outbox.claim(20, 30_000)).await.expect("claim")
}

fn text(notice: &Notice, locale: Locale) -> String {
    render_notice(notice, ORIGIN, &Redactor::default(), locale).0
}

/// The stored digest notices in page order.
async fn digests(world: &World) -> Vec<Notice> {
    world
        .json("SELECT payload FROM olympus.outbox WHERE kind = 'digest' ORDER BY dedupe_key")
        .await
        .into_iter()
        .map(|payload| serde_json::from_value(payload).expect("notice"))
        .collect()
}

#[tokio::test]
async fn digest_lists_every_action_once() {
    let world = setup_at(at("2027-01-15T07:00:00Z")).await;
    for _ in 0..45 {
        world.send("/inbox").await;
    }
    world.clock.set(at(MORNING));
    project(&outbox(&world)).await;

    let pages = digests(&world).await;
    assert_eq!(pages.len(), 3);
    let mut lines = Vec::new();
    for (index, notice) in pages.iter().enumerate() {
        let page = notice.digest.as_ref().expect("digest page");
        assert_eq!(
            (page.page, page.pages, page.bot_actions),
            (index as u32 + 1, 3, 45)
        );
        assert_eq!(page.lines.len(), [20, 20, 5][index]);
        lines.extend(page.lines.clone());
    }
    assert!(
        lines.iter().all(|line| line == "07:00 inbox - ok"),
        "{lines:?}"
    );
    assert!(
        text(&pages[0], Locale::En).starts_with("Daily digest · 2027-01-15\nBot actions: 45\n")
    );
    assert!(text(&pages[1], Locale::En).starts_with("Daily digest · 2027-01-15 · page 2/3\n"));
    let keys = world
        .json("SELECT to_jsonb(dedupe_key) FROM olympus.outbox WHERE kind = 'digest' AND priority = 'low' AND decision_key IS NULL AND project_id IS NULL ORDER BY dedupe_key")
        .await;
    assert_eq!(
        keys,
        [1, 2, 3].map(|page| json!(format!("digest:2027-01-15:{page}")))
    );
}

#[tokio::test]
async fn digest_covers_actions_since_the_previous_one() {
    let world = setup_at(at(MORNING)).await;
    let outbox = outbox(&world);
    project(&outbox).await;
    world.clock.set(at("2027-01-15T09:00:00Z"));
    world.send("/inbox").await;
    // No projection on the 16th: the action is older than 24 hours at the next digest.
    world.clock.set(at("2027-01-17T08:00:00Z"));
    project(&outbox).await;

    let pages = digests(&world).await;
    assert_eq!(pages.len(), 2);
    let page = pages[1].digest.as_ref().expect("digest page");
    assert_eq!(page.bot_actions, 1);
    assert_eq!(page.lines, ["09:00 inbox - ok"]);
}

const DIGEST_ROWS: &str = "SELECT count(*) FROM olympus.outbox WHERE kind = 'digest'";

#[tokio::test]
async fn digest_once_per_day() {
    let world = setup_at(at("2027-01-15T07:59:00Z")).await;
    let outbox = outbox(&world);
    for (now, expected) in [
        ("2027-01-15T07:59:00Z", 0),
        (MORNING, 1),
        ("2027-01-15T09:00:00Z", 1),
        ("2027-01-16T07:59:00Z", 1),
        ("2027-01-16T08:00:00Z", 2),
    ] {
        world.clock.set(at(now));
        project(&outbox).await;
        assert_eq!(world.count(DIGEST_ROWS).await, expected, "{now}");
    }
}

#[tokio::test]
async fn digest_without_usage_says_not_recorded() {
    let world = setup_at(at(MORNING)).await;
    let pages = {
        project(&outbox(&world)).await;
        digests(&world).await
    };
    assert_eq!(pages.len(), 1);
    assert_eq!(
        text(&pages[0], Locale::En),
        "Daily digest · 2027-01-15\nBot actions: 0\nUsage (24h): usage not recorded yet\nFinished: 0 · Parked: 0 · Blocked: 0 · Pending decisions: 0"
    );
}

struct FixedUsage(HashMap<Uuid, u64>);

#[async_trait]
impl RunUsage for FixedUsage {
    async fn run_usd_micros(&self, _project: ProjectId, run: RunId) -> Option<u64> {
        self.0.get(&run.0).copied()
    }
}

#[tokio::test]
async fn digest_sums_usage_over_window_runs() {
    let world = setup_at(at(MORNING)).await;
    let first = world.run("T-1", "First", "running", None).await;
    let second = world.run("T-2", "Second", "running", None).await;
    world
        .exec("UPDATE olympus.run SET created_at = '2027-01-15T07:00:00Z'")
        .await;
    let usage = FixedUsage(HashMap::from([(first.id, 400_000), (second.id, 850_000)]));
    let outbox = outbox(&world).with_usage(Arc::new(usage));
    project(&outbox).await;
    let pages = digests(&world).await;
    let rendered = text(&pages[0], Locale::En);
    assert!(rendered.contains("\nUsage (24h): $1.25\n"), "{rendered}");
}

async fn reminders(world: &World) -> Vec<Value> {
    world
        .json("SELECT jsonb_build_object('key', dedupe_key, 'state', state, 'priority', priority, 'decision', decision_key, 'resolved', resolved_at IS NOT NULL) FROM olympus.outbox WHERE kind = 'reminder' ORDER BY dedupe_key")
        .await
}

#[tokio::test]
async fn reminders_fire_on_schedule() {
    let world = setup_at(at("2027-01-15T10:00:00Z")).await;
    let run = world.run("T-1", "First", "running", None).await;
    let step = world.step(&run, "ask", "human", "waiting").await;
    let since = world.clock.now().timestamp_micros();
    let outbox = outbox(&world);
    let reminder = |n: u32, state: &str, resolved: bool| {
        json!({"key":format!("reminder:step:{step}:{since}:{n}"),"state":state,"priority":"high",
            "decision":format!("step:{step}"),"resolved":resolved})
    };
    project(&outbox).await;
    world.clock.advance(Duration::seconds(3_599));
    project(&outbox).await;
    assert!(reminders(&world).await.is_empty());
    world.clock.advance(Duration::seconds(1));
    project(&outbox).await;
    project(&outbox).await;
    assert_eq!(reminders(&world).await, [reminder(1, "pending", false)]);
    world.clock.advance(Duration::hours(3));
    project(&outbox).await;
    assert_eq!(
        reminders(&world).await,
        [reminder(1, "pending", false), reminder(2, "pending", false)]
    );

    seed::approve(&world.db, &run, step, world.clock.now()).await;
    project(&outbox).await;
    world.clock.advance(Duration::hours(48));
    project(&outbox).await;
    assert_eq!(
        reminders(&world).await,
        [
            reminder(1, "suppressed", true),
            reminder(2, "suppressed", true)
        ]
    );
}

#[tokio::test]
async fn second_block_is_reminded_again() {
    let world = setup_at(at("2027-01-15T10:00:00Z")).await;
    let run = world
        .run("T-1", "Stuck", "blocked", Some("gate_failed"))
        .await;
    let outbox = outbox(&world);
    let block = |status: &str, reason: &str| {
        format!(
            "UPDATE olympus.run SET status = '{status}', status_reason = {reason}, updated_at = '{}' WHERE id = '{}'",
            world.clock.now().to_rfc3339(),
            run.id
        )
    };
    project(&outbox).await;
    world.clock.advance(Duration::hours(1));
    project(&outbox).await;
    assert_eq!(reminders(&world).await.len(), 1);

    world.exec(&block("running", "NULL")).await;
    project(&outbox).await;
    world.clock.advance(Duration::hours(1));
    world.exec(&block("blocked", "'gate_failed'")).await;
    project(&outbox).await;
    world.clock.advance(Duration::hours(1));
    project(&outbox).await;
    let rows = reminders(&world).await;
    assert_eq!(rows.len(), 2, "one reminder per episode: {rows:?}");
}

#[tokio::test]
async fn low_priority_held_in_quiet_hours() {
    let world = setup_at(at("2027-01-15T20:30:00Z")).await;
    world
        .exec(&format!("INSERT INTO olympus.owner_preference (member_id, timezone, updated_at) VALUES ('{}', 'Europe/Kyiv', now())", world.owner.as_uuid()))
        .await;
    world.run("T-1", "Done", "succeeded", None).await;
    let outbox = outbox(&world);
    project(&outbox).await;
    let stored = "SELECT jsonb_build_object('state', state, 'available_at', available_at) FROM olympus.outbox WHERE kind = 'task_finished'";
    let before = world.json(stored).await;
    assert_eq!(before.len(), 1);
    assert!(claim(&outbox).await.is_empty());
    assert_eq!(world.json(stored).await, before);
    assert_eq!(before[0]["state"], "pending");

    world.clock.set(at("2027-01-16T06:00:00Z"));
    let kinds: Vec<NoticeKind> = claim(&outbox).await.iter().map(|c| c.notice.kind).collect();
    assert!(kinds.contains(&NoticeKind::TaskFinished), "{kinds:?}");
}

#[tokio::test]
async fn incident_and_high_priority_bypass() {
    let world = setup_at(at("2027-01-15T23:00:00Z")).await;
    world
        .run("T-1", "Stuck", "blocked", Some("gate_failed"))
        .await;
    let outbox = outbox(&world);
    project(&outbox).await;
    let incident = NewOutbox {
        notice: Notice::new(NoticeKind::Incident),
        priority: "low",
        dedupe_key: "incident:fixture".to_owned(),
        decision_key: None,
    };
    let mut conn = within(world.db.app.acquire()).await.expect("connection");
    within(enqueue(&mut conn, world.clock.as_ref(), &incident))
        .await
        .expect("enqueue");
    let claimed = claim(&outbox).await;
    let mut kinds: Vec<&str> = claimed.iter().map(|c| c.notice.kind.as_str()).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["incident", "run_blocked"]);
}

#[tokio::test]
async fn locale_uk_replies_and_notices() {
    let world = setup().await;
    world.set_cap(6).await;
    world
        .exec(&format!("INSERT INTO olympus.owner_preference (member_id, locale, quiet_start, quiet_end, digest_time, updated_at) VALUES ('{}', 'uk', '00:00', '00:00', '23:59:59.999999', now())", world.owner.as_uuid()))
        .await;
    let reply = CommandReply::PauseAll(PauseAllOutcome::Paused { previous: 6 });
    let uk = render_command(&reply, Locale::Uk);
    assert_eq!(world.ask("/pause").await, uk);
    assert_ne!(uk, render_command(&reply, Locale::En));

    let run = world.run("T-1", "First", "running", None).await;
    world.step(&run, "ask", "human", "waiting").await;
    project(&outbox(&world)).await;
    let notice: Notice = serde_json::from_value(
        world
            .json("SELECT payload FROM olympus.outbox")
            .await
            .remove(0),
    )
    .expect("notice");
    let (status, body) = world
        .gateway(
            "/api/v1/owner-channel/outbox/claim",
            json!({"limit":10,"lease_ms":30000}),
        )
        .await;
    assert_eq!(status.as_u16(), 200, "{body}");
    assert_eq!(
        body["messages"][0]["ops"][0]["text"],
        text(&notice, Locale::Uk)
    );
    assert_ne!(text(&notice, Locale::Uk), text(&notice, Locale::En));
}

#[tokio::test]
async fn preferences_route_validates() {
    let world = setup().await;
    let owner = session_for(&world.db, world.owner, 0).await;
    let uri = "/api/v1/owner-channel/preferences";
    let (status, body) = world.portal(&owner, "GET", uri, None).await;
    let defaults = json!({"locale":"en","timezone":"UTC","quiet_start":"22:00","quiet_end":"08:00","digest_time":"08:00"});
    assert_eq!((status.as_u16(), body), (200, defaults.clone()));
    let saved = json!({"locale":"uk","timezone":"Europe/Kyiv","quiet_start":"23:00","quiet_end":"07:00","digest_time":"09:30"});
    let (status, body) = world.portal(&owner, "POST", uri, Some(saved.clone())).await;
    assert_eq!((status.as_u16(), &body), (200, &saved));

    for (field, value) in [
        ("locale", "fr"),
        ("timezone", "Mars/Base"),
        ("quiet_start", "25:00"),
    ] {
        let mut bad = saved.clone();
        bad[field] = json!(value);
        let (status, body) = world.portal(&owner, "POST", uri, Some(bad)).await;
        assert_eq!(status.as_u16(), 422, "{field}: {body}");
        assert_eq!(body["error"]["code"], "invalid_request");
        assert!(
            body["error"]["fields"].to_string().contains(field),
            "{body}"
        );
    }
    assert_eq!(world.portal(&owner, "GET", uri, None).await.1, saved);

    let observer = insert_observer(&world.db, "observer-sub", &[]).await;
    let observer = session_for(&world.db, observer, 0).await;
    let (status, body) = world.portal(&observer, "GET", uri, None).await;
    assert_eq!(
        (status.as_u16(), &body["error"]["code"]),
        (403, &json!("forbidden"))
    );
    let (status, _) = world.portal(&observer, "POST", uri, Some(defaults)).await;
    assert_eq!(status.as_u16(), 403);
}
