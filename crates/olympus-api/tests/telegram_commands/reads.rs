//! `/inbox`, `/status`, `/runs`, `/quota`, `/usage` and the command audit.

use chrono::Duration;
use olympus_domain::{
    clock::Clock,
    owner_channel::{Reply, ReplyButton},
};
use olympus_testkit::telegram::seed;
use serde_json::json;

use crate::support::*;

#[tokio::test]
async fn inbox_command_lists_items_with_age() {
    let world = setup().await;
    let now = world.clock.now();
    let older = world.run("T-1", "Older", "running", None).await;
    seed::step(
        &world.db,
        &older,
        "ask",
        "human",
        "waiting",
        now - Duration::minutes(125),
    )
    .await;
    let newer = world.run("T-2", "Newer", "running", None).await;
    seed::step(
        &world.db,
        &newer,
        "prod",
        "human",
        "waiting",
        now - Duration::minutes(3),
    )
    .await;

    let replies = world.send("/inbox").await;
    assert_eq!(
        texts(&replies),
        ["Inbox (2)\n1. Decision · T-1 · 2h 5m\n2. Production approval · T-2 · 3m"]
    );
    assert_eq!(
        buttons(&replies),
        [ReplyButton::Url {
            text: "Open inbox".to_owned(),
            url: format!("{ORIGIN}/#inbox"),
        }]
    );
}

#[tokio::test]
async fn inbox_empty() {
    let world = setup().await;
    assert_eq!(world.ask("/inbox").await, "Inbox is empty");
}

#[tokio::test]
async fn status_command_for_known_and_unknown_task() {
    let world = setup().await;
    let run = world.run("T-1", "Ship it", "running", None).await;
    world.step(&run, "developer", "agent", "ready").await;
    assert_eq!(
        world.ask("/status t-1").await,
        "T-1 · Ship it\nState: running\nRun: running\nStep: developer (ready)"
    );
    let blocked = world
        .run("T-2", "Stuck", "blocked", Some("gate_failed"))
        .await;
    world.step(&blocked, "qa", "gate", "blocked").await;
    assert_eq!(
        world.ask("/status T-2").await,
        "T-2 · Stuck\nState: blocked\nRun: blocked · gate_failed\nStep: qa (blocked)"
    );
    assert_eq!(world.ask("/status T-999").await, "No task T-999");
}

#[tokio::test]
async fn status_requires_valid_key() {
    let world = setup().await;
    for text in ["/status", "/status nope", "/status T-1234567890"] {
        assert_eq!(world.ask(text).await, "Usage: /status T-12", "{text}");
    }
}

#[tokio::test]
async fn runs_command_lists_live_runs_with_buttons() {
    let world = setup().await;
    assert_eq!(world.ask("/runs").await, "No active runs");
    let first = world.run("T-1", "First", "running", None).await;
    world.step(&first, "developer", "agent", "ready").await;
    world.clock.advance(Duration::seconds(5));
    let second = world
        .run("T-2", "Second", "blocked", Some("gate_failed"))
        .await;
    world.step(&second, "qa", "gate", "blocked").await;
    world.run("T-3", "Done", "succeeded", None).await;

    let replies = world.send("/runs").await;
    assert_eq!(
        texts(&replies),
        ["T-2 · blocked · gate_failed · qa\nT-1 · running · developer"]
    );
    let mut labels: Vec<String> = buttons(&replies)
        .into_iter()
        .map(|button| match button {
            ReplyButton::Callback { text, data } => {
                assert_eq!(data.len(), 32, "{text}");
                text
            }
            ReplyButton::Url { text, .. } => panic!("unexpected link {text}"),
        })
        .collect();
    labels.sort();
    assert_eq!(labels, ["Cancel T-1", "Cancel T-2", "Pause T-1"]);
    assert!(matches!(replies[0], Reply::Send { .. }));
}

#[tokio::test]
async fn quota_command_shows_cap_pause_and_parked() {
    let world = setup().await;
    world.set_cap(6).await;
    assert_eq!(world.ask("/quota").await, "Agent Job cap: 6 (active 0)");
    let timed = world
        .run("T-3", "Timed", "blocked", Some("quota_exhausted"))
        .await;
    let step = world.step(&timed, "developer", "agent", "blocked").await;
    let due = world.clock.now() + Duration::hours(2);
    seed::retry_timer(&world.db, &timed, step, due).await;
    world
        .run("T-4", "Untimed", "blocked", Some("quota_exhausted"))
        .await;
    let paused_at = world.clock.now().format("%H:%M");
    world.send("/pause").await;

    let text = world.ask("/quota").await;
    let mut lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert_eq!(lines[0], "Agent Job cap: 0 (active 0)");
    assert_eq!(
        lines[1],
        format!("Paused from Telegram since {paused_at} UTC")
    );
    lines[2..].sort_unstable();
    assert_eq!(
        lines[2],
        format!("T-3 · resumes {} UTC", due.format("%H:%M"))
    );
    assert_eq!(lines[3], "T-4 · resume time unknown");
}

#[tokio::test]
async fn usage_command_without_recorded_usage() {
    let world = setup().await;
    world.run("T-1", "First", "running", None).await;
    assert_eq!(
        world.ask("/usage").await,
        "Usage, last 24 hours\nT-1 · usage not recorded\nTotal: usage not recorded yet"
    );
}

#[tokio::test]
async fn every_command_is_audited() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    let commands = [
        ("/inbox", "inbox", None, "ok"),
        ("/status T-1", "status", Some("T-1"), "ok"),
        ("/status nope", "status", None, "usage"),
        ("/runs", "runs", None, "ok"),
        ("/quota", "quota", None, "ok"),
        ("/usage", "usage", None, "ok"),
        ("/pause", "pause", None, "ok"),
        ("/resume", "resume", None, "ok"),
    ];
    let mut expected = Vec::new();
    for (index, (text, command, target, outcome)) in commands.into_iter().enumerate() {
        world.send(text).await;
        expected.push(
            json!({"schema_version":1,"channel":"telegram","update_id":index + 1,
            "command":command,"target":target,"outcome":outcome}),
        );
    }
    let audited = world
        .json("SELECT payload FROM olympus.audit_event WHERE event_name = 'telegram.command.executed' ORDER BY seq")
        .await;
    assert_eq!(audited, expected);
    let owner = format!("owner:{}", world.owner.as_uuid());
    assert_eq!(
        world
            .count(&format!("SELECT count(*) FROM olympus.audit_event WHERE event_name = 'telegram.command.executed' AND actor = '{owner}'"))
            .await,
        8
    );

    let replies = world.send("/runs").await;
    let pause = data(&replies, "Pause T-1");
    world.press(&pause).await;
    world.press(&pause).await;
    let pressed = world
        .json("SELECT payload FROM olympus.audit_event WHERE event_name = 'telegram.action.applied' ORDER BY seq")
        .await;
    assert_eq!(pressed.len(), 2, "{pressed:?}");
    for (payload, outcome) in pressed.iter().zip(["applied", "used"]) {
        assert_eq!(payload["schema_version"], 1);
        assert_eq!(payload["channel"], "telegram");
        assert_eq!(payload["action"], "pause_run");
        assert_eq!(payload["run_id"], json!(run.id));
        assert_eq!(payload["outcome"], outcome);
        assert!(!payload.to_string().contains(&pause), "{payload}");
    }
}
