//! A run started in the portal and steered only from Telegram, with the browser closed
//! (owner-channel T7, AC-07).
//!
//! One scenario on a disposable database, the real router and gateway and the fake Bot API:
//! a quota park, a pause and resume, a retry of a blocked step, the wait for production
//! approval, and the bot's attempts at production actions.

#[path = "telegram_gateway/support.rs"]
#[allow(dead_code)]
mod support;

#[path = "owner_channel_e2e/flow.rs"]
mod flow;

#[path = "owner_channel_e2e/record.rs"]
mod record;

use std::time::Duration;

use chrono::Utc;
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    owner_channel::{CommandReply, Locale, Msg, render, render_command},
    workflow::agent_graph::agent_delivery_graph,
};
use olympus_postgres::workflow::{
    revisions::publish_revision, seed::create_project_with_default_workflow,
};
use olympus_testkit::{fixtures, telegram::SentMessage};
use serde_json::{Value, json};
use support::*;
use uuid::Uuid;

#[tokio::test]
async fn browser_closed_run_is_steered_only_from_telegram() {
    let lines = tokio::time::timeout(Duration::from_secs(120), scenario())
        .await
        .expect("the scenario finishes within 120 s");
    for line in lines {
        println!("{line}");
    }
}

/// Runs the scenario and returns the evidence lines to print.
async fn scenario() -> Vec<String> {
    let world = setup().await;
    within(
        sqlx::query("UPDATE olympus.capacity SET max_active = 6 WHERE scope = 'agent_jobs'")
            .execute(&world.db.admin),
    )
    .await
    .expect("job cap");
    let project = within(create_project_with_default_workflow(
        &world.db.app,
        world.clock.as_ref(),
        "delivery-e2e",
        "Delivery",
        &Actor::System,
    ))
    .await
    .expect("project");
    within(publish_revision(
        &world.db.app,
        world.clock.as_ref(),
        project,
        "delivery",
        &agent_delivery_graph(),
        &Actor::System,
    ))
    .await
    .expect("publish the delivery graph");
    let task = within(fixtures::insert_task(&world.db, project, "T-1", "Task")).await;
    let task_id = task.id.to_string();

    // Portal, once: the browser starts the run and is closed.
    let started = world.clock.now();
    let run = flow::start_from_portal(&world, project, &task_id).await;
    let run_sql = format!("'{run}'");
    let driver = flow::Driver::new(&world);
    let mut script = flow::Script {
        quota_once: true,
        gate_fails: true,
        gate_claims: 0,
    };

    // Phase 1: quota park.
    driver.drive(&mut script).await;
    world.cycle().await;
    assert_eq!(
        flow::run_status(&world, run).await,
        ("blocked".to_owned(), Some("quota_exhausted".to_owned()))
    );
    let timers: Vec<(chrono::DateTime<Utc>, chrono::DateTime<Utc>)> = within(
        sqlx::query_as(&format!(
            "SELECT created_at, due_at FROM olympus.timer WHERE run_id = {run_sql} AND kind = 'retry' AND state = 'pending'"
        ))
        .fetch_all(&world.db.admin),
    )
    .await
    .expect("retry timers");
    assert_eq!(timers.len(), 1, "{timers:?}");
    assert_eq!(timers[0].1 - timers[0].0, chrono::Duration::seconds(900));
    world.fake.push_text(USER, USER, "/quota");
    world.cycle().await;
    assert_eq!(world.notices("Quota parked · T-1").len(), 1);
    assert!(
        world
            .fake
            .messages()
            .iter()
            .any(|m| m.text.lines().any(|line| line.starts_with("T-1 · resumes"))),
        "{:?}",
        world.fake.messages()
    );

    // Phase 2: pause, the park timer fires, nothing is claimed while paused, then resume.
    world.fake.push_text(USER, USER, "/pause");
    world.cycle().await;
    assert_eq!(cap(&world).await, 0);
    world.clock.advance(chrono::Duration::seconds(901));
    assert_eq!(driver.fire_timers().await, 1);
    assert_eq!(
        flow::run_status(&world, run).await,
        ("running".to_owned(), None)
    );
    assert!(driver.next_claim().await.is_none(), "no claim while paused");
    world.fake.push_text(USER, USER, "/resume");
    world.cycle().await;
    assert_eq!(cap(&world).await, 6);
    driver.drive(&mut script).await;
    let developed = world
        .count(&format!(
            "SELECT count(*) FROM olympus.step WHERE run_id = {run_sql} AND node_key = 'developer' AND status = 'succeeded'"
        ))
        .await;
    assert!(developed >= 1, "the developer succeeds after resume");

    // Phase 3: the gate fails until the owner retries the blocked step.
    driver.drive(&mut script).await;
    world.cycle().await;
    assert_eq!(
        flow::run_status(&world, run).await,
        (
            "blocked".to_owned(),
            Some("rework_limit_reached".to_owned())
        )
    );
    assert_eq!(script.gate_claims, 4);
    let blocked = world.notices("Run blocked · T-1");
    assert_eq!(blocked.len(), 1, "{blocked:?}");
    let retry = button(&blocked[0], "Retry step T-1");
    world
        .fake
        .push_callback(USER, USER, blocked[0].message_id, &retry);
    world.cycle().await;
    assert!(
        message(&world, blocked[0].message_id)
            .edits
            .iter()
            .any(|(text, _)| text == "Retrying T-1."),
        "{:?}",
        message(&world, blocked[0].message_id)
    );
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.bot_action WHERE action::text = 'rerun_step' AND result = 'applied'")
            .await,
        1
    );
    assert_eq!(
        world
            .count(&format!(
                "SELECT count(*) FROM olympus.execution_history WHERE run_id = {run_sql} AND event_name = 'workflow.run.rerun_started' AND payload->>'channel' = 'telegram'"
            ))
            .await,
        1
    );
    script.gate_fails = false;
    driver.drive(&mut script).await;
    world.cycle().await;

    // Phase 4: the run waits at the production approval step.
    assert_eq!(
        flow::run_status(&world, run).await,
        ("running".to_owned(), None)
    );
    let production = world.notices("Production approval needed · T-1");
    assert_eq!(production.len(), 1, "{production:?}");
    let (approval, approval_status): (Uuid, String) = within(
        sqlx::query_as(&format!(
            "SELECT id, status::text FROM olympus.step WHERE run_id = {run_sql} AND node_key = 'approval'"
        ))
        .fetch_one(&world.db.admin),
    )
    .await
    .expect("approval step");
    assert_eq!(approval_status, "waiting");

    // Phase 5: the bot offers no production action.
    let unknown = render(&Msg::UnknownCommand, Locale::En);
    for command in ["/approve", "/deploy", "/rollback"] {
        world.fake.push_text(USER, USER, command);
    }
    world.cycle().await;
    assert_eq!(
        world
            .fake
            .messages()
            .iter()
            .filter(|m| m.text == unknown)
            .count(),
        3
    );
    assert!(
        production[0]
            .buttons
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_array)
            .flatten()
            .all(|button| button.get("callback_data").is_none()),
        "the production notice carries callback data: {:?}",
        production[0].buttons
    );
    let prompt = production[0].message_id;
    world.fake.push_raw(json!({"message": {
        "message_id": 9_000_001,
        "from": {"id": USER, "is_bot": false, "first_name": "Olena"},
        "chat": {"id": USER, "type": "private"},
        "date": 1_800_000_000,
        "text": "yes",
        "reply_to_message": {
            "message_id": prompt,
            "chat": {"id": USER, "type": "private"},
            "date": 1_800_000_000,
            "text": production[0].text,
        },
    }}));
    world.cycle().await;
    let portal_only = render_command(&CommandReply::PortalOnly, Locale::En);
    assert_eq!(
        world
            .fake
            .messages()
            .iter()
            .filter(|m| m.text == portal_only)
            .count(),
        1
    );
    world
        .fake
        .push_callback(USER, USER, prompt, &format!("approve:{approval}"));
    world
        .fake
        .push_callback(USER, USER, blocked[0].message_id, &retry);
    world.cycle().await;
    let answers: Vec<Value> = world.fake.answered_callbacks();
    let unknown_button = render_command(&CommandReply::UnknownButton, Locale::En);
    assert!(
        answers.iter().any(|a| a["text"] == unknown_button),
        "{answers:?}"
    );
    assert!(
        answers.iter().any(|a| a["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("Already used"))),
        "{answers:?}"
    );
    driver.drive(&mut script).await;
    world.cycle().await;

    assert_eq!(
        world.count("SELECT count(*) FROM olympus.approval").await,
        0
    );
    assert_eq!(world.count("SELECT count(*) FROM olympus.signal").await, 0);
    assert_eq!(flow::step_status(&world, run, "approval").await, "waiting");
    assert_eq!(flow::step_status(&world, run, "deploy").await, "pending");
    assert_eq!(
        world
            .count(&format!(
                "SELECT count(*) FROM olympus.attempt a JOIN olympus.step s ON s.id = a.step_id WHERE s.run_id = {run_sql} AND s.node_key = 'deploy'"
            ))
            .await,
        0
    );
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.operation WHERE kind = 'deploy'")
            .await,
        0
    );

    record::record(&world, run, &task_id, approval, started).await
}

async fn cap(world: &World) -> i64 {
    world
        .count("SELECT max_active::bigint FROM olympus.capacity WHERE scope = 'agent_jobs'")
        .await
}

fn message(world: &World, id: i64) -> SentMessage {
    world
        .fake
        .messages()
        .into_iter()
        .find(|m| m.message_id == id)
        .expect("a sent message")
}

/// The callback data of the inline button labelled `label`.
fn button(message: &SentMessage, label: &str) -> String {
    message
        .buttons
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
        .find(|button| button["text"] == label)
        .and_then(|button| button["callback_data"].as_str())
        .map_or_else(
            || panic!("no {label:?} in {:?}", message.buttons),
            str::to_owned,
        )
}
