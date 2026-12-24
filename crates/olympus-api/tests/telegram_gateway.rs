//! The polling gateway with outbox delivery against a fake Bot API (owner-channel T3, AC-03).

#[path = "telegram_gateway/support.rs"]
mod support;

#[path = "telegram_gateway/delivery.rs"]
mod delivery;

use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::Duration,
};

use olympus_domain::{clock::Clock, owner_channel::token::mint_owner_channel_token};
use olympus_testkit::{
    owner_channel::{session_for, update_message},
    telegram::{Failure, FakeBotApi, seed},
};
use serde_json::{Value, json};
use support::*;

fn channel(state: &str, reason: Option<&str>) -> (String, Option<String>) {
    (state.to_owned(), reason.map(str::to_owned))
}

async fn health(world: &World) -> (String, Option<String>) {
    let (state, reason, _) = world.channel().await;
    (state, reason)
}

#[tokio::test]
async fn second_poller_is_reported() {
    let world = setup().await;
    world.fake.hold_get_updates(true);
    let second = world.new_gateway(None);
    let first = world.gateway.poll_once();
    let other = async {
        eventually("the first long poll", || world.fake.is_polling()).await;
        let _ = within(second.poll_once()).await;
        assert_eq!(
            health(&world).await,
            channel("degraded", Some("polling_conflict"))
        );
        assert_eq!(world.slept(), [Duration::from_secs(30)]);
        world.fake.hold_get_updates(false);
    };
    let _ = within(async { tokio::join!(first, other) }).await;
}

#[tokio::test]
async fn offset_follows_committed_updates() {
    let world = setup().await;
    world.fake.push_text(USER, USER, "one");
    let last = world.fake.push_text(USER, USER, "two");
    world.poll().await;
    assert_eq!(world.fake.messages().len(), 2);
    assert_eq!(
        world
            .count("SELECT count(*) FROM olympus.telegram_update")
            .await,
        2
    );
    world.poll().await;
    let polls = world.fake.calls_of("getUpdates");
    assert_eq!(polls[0].get("offset"), None, "{polls:?}");
    assert_eq!(polls[1]["offset"], last + 1);
    assert_eq!(
        polls[0]["allowed_updates"],
        json!(["message", "callback_query"])
    );
}

#[tokio::test]
async fn api_failure_keeps_offset() {
    let world = setup().await;
    let gateway = world.new_gateway(Some(Break::BeforePost));
    let id = world.fake.push_text(USER, USER, "/unlink");
    let _ = within(gateway.poll_once()).await;
    assert_eq!(world.active_bindings().await, 1);
    let _ = within(gateway.poll_once()).await;
    assert_eq!(world.fake.confirmed_offset(), 0, "nothing was confirmed");
    assert_eq!(world.revocations().await, 1);
    let _ = within(gateway.poll_once()).await;
    assert_eq!(world.fake.confirmed_offset(), id + 1);
    assert_eq!(world.revocations().await, 1);
}

#[tokio::test]
async fn restart_after_commit_does_not_repeat() {
    let world = setup().await;
    let crashing = world.new_gateway(Some(Break::AfterPost));
    let id = world.fake.push_text(USER, USER, "/unlink");
    let _ = within(crashing.poll_once()).await;
    assert_eq!(world.revocations().await, 1);
    // The restarted process has no offset, so Telegram sends the update again.
    world.poll().await;
    assert_eq!(world.fake.confirmed_offset(), 0);
    assert_eq!(world.revocations().await, 1);
    assert!(
        world.fake.messages().is_empty(),
        "a duplicate sends nothing"
    );
    world.poll().await;
    assert_eq!(world.fake.confirmed_offset(), id + 1);
}

#[tokio::test]
async fn duplicate_update_is_noop() {
    let world = setup().await;
    let id = world.fake.push_text(USER, USER, "hello");
    world.poll().await;
    assert_eq!(world.fake.messages().len(), 1);
    let bindings = "SELECT count(*) FROM olympus.telegram_binding";
    let audits = "SELECT count(*) FROM olympus.audit_event";
    let before = (world.count(bindings).await, world.count(audits).await);
    world.fake.redeliver(id);
    world.poll().await;
    assert_eq!(world.fake.calls_of("getUpdates").len(), 2);
    assert_eq!(world.fake.messages().len(), 1);
    assert_eq!(
        (world.count(bindings).await, world.count(audits).await),
        before
    );
}

#[tokio::test]
async fn update_id_reused_after_48h_is_handled() {
    let world = setup().await;
    let id = world.fake.push_text(USER, USER, "hello");
    world.poll().await;
    assert_eq!(world.fake.messages().len(), 1);
    world
        .clock
        .advance(chrono::Duration::hours(48) + chrono::Duration::seconds(1));
    world.fake.redeliver(id);
    let restarted = world.new_gateway(None);
    let _ = within(restarted.poll_once()).await;
    assert_eq!(world.fake.messages().len(), 2);
}

#[tokio::test]
async fn waiting_step_is_sent_and_recorded() {
    let world = setup().await;
    let (run, step) = world.waiting_step("Pick a database").await;
    world.cycle().await;
    let messages = world.fake.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    let sent = &messages[0];
    assert_eq!(sent.chat_id, USER);
    assert_eq!(
        sent.text,
        format!(
            "Decision needed · {}\nPick a database\nClarify scope\nRun {}",
            run.task_key,
            &run.id.to_string()[..8]
        )
    );
    assert_eq!(
        sent.buttons,
        json!([[{"text": "Open in Olympus", "url": format!("{ORIGIN}/#inbox/step:{step}")}]])
    );
    let rows = world.outbox_json().await;
    assert_eq!(rows[0]["state"], "delivered", "{rows:?}");
    let recorded = world
        .count(&format!(
            "SELECT count(*) FROM olympus.telegram_message WHERE chat_id = {USER} AND message_id = {}",
            sent.message_id
        ))
        .await;
    assert_eq!(recorded, 1);
}

#[tokio::test]
async fn resolution_edits_same_message() {
    let world = setup().await;
    let (run, step) = world.waiting_step("Pick a database").await;
    world.cycle().await;
    seed::approve(&world.db, &run, step, world.clock.now()).await;
    world.cycle().await;
    world.cycle().await;
    let messages = world.fake.messages();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].edits.len(), 1, "{messages:?}");
    let text = messages[0].current_text();
    assert!(
        text.starts_with(&format!(
            "Resolved · {}\nOutcome: approved\nBy: owner via portal at ",
            run.task_key
        )),
        "{text}"
    );
    assert_eq!(*messages[0].current_buttons(), json!([]));
}

#[tokio::test]
async fn rate_limit_waits_retry_after() {
    let world = setup().await;
    world.waiting_step("Limited").await;
    world.fake.fail_next(
        "sendMessage",
        Failure::TooManyRequests { retry_after: 3 },
        1,
    );
    world.cycle().await;
    world.cycle().await;
    assert_eq!(world.slept(), [Duration::from_secs(3)]);
    assert_eq!(world.fake.messages().len(), 1);
    assert_eq!(world.outbox_json().await[0]["state"], "delivered");
}

/// A decision whose delivery Telegram answered with 403.
async fn blocked_world() -> World {
    let world = setup().await;
    world.waiting_step("Blocked bot").await;
    world.fake.fail_next("sendMessage", Failure::Forbidden, 1);
    world.cycle().await;
    world
}

#[tokio::test]
async fn forbidden_marks_channel_unavailable() {
    let world = blocked_world().await;
    assert_eq!(
        health(&world).await,
        channel("unavailable", Some("blocked_by_user"))
    );
    let audited = world
        .count("SELECT count(*) FROM olympus.audit_event WHERE event_name = 'telegram.channel.state_changed' AND actor = 'machine:owner-channel' AND payload->>'state' = 'unavailable'")
        .await;
    assert_eq!(audited, 1);
    world.clock.advance(chrono::Duration::seconds(600));
    world.cycle().await;
    world.cycle().await;
    assert_eq!(world.fake.calls_of("sendMessage").len(), 1);
    assert_eq!(world.outbox_json().await[0]["state"], "pending");
}

#[tokio::test]
async fn owner_update_clears_unavailable() {
    let world = blocked_world().await;
    world.fake.push_text(USER, USER, "hello");
    world.cycle().await;
    assert_eq!(health(&world).await, channel("ok", None));
    assert_eq!(world.notices("Decision needed").len(), 1);
    assert_eq!(world.outbox_json().await[0]["state"], "delivered");
}

#[tokio::test]
async fn gateway_token_opens_only_gateway_routes() {
    let world = setup().await;
    let token = mint_owner_channel_token(&KEY, world.clock.now() + chrono::Duration::seconds(60));
    let client = reqwest::Client::new();
    let call = async |method: reqwest::Method, path: &str, token: Option<&str>, body: &Value| {
        let mut request = client.request(method, format!("{}{path}", world.api_url));
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = within(request.json(body).send()).await.expect("request");
        let status = response.status().as_u16();
        (
            status,
            response.json::<Value>().await.unwrap_or(Value::Null),
        )
    };
    let post = reqwest::Method::POST;
    let base = "/api/v1/owner-channel";
    let unknown = format!("{base}/outbox/{}/result", uuid::Uuid::now_v7());
    let update = serde_json::to_value(update_message(1, USER, USER, "hello")).expect("update");
    let claim = json!({"limit": 10, "lease_ms": 30000});
    let state = json!({"state": "ok", "reason": null, "detail": null});
    let result = json!({"outcome": "retry", "retry_after_s": 1});

    let gateway_routes = [
        (format!("{base}/updates"), &update, 200),
        (format!("{base}/outbox/claim"), &claim, 200),
        (unknown.clone(), &result, 404),
        (format!("{base}/channel-state"), &state, 200),
    ];
    for (path, body, expected) in &gateway_routes {
        let (status, answer) = call(post.clone(), path, Some(&token), body).await;
        assert_eq!(status, *expected, "{path} {answer}");
        let (status, _) = call(post.clone(), path, None, body).await;
        assert_eq!(status, 401, "{path} without a token");
    }
    let (_, answer) = call(post.clone(), &unknown, Some(&token), &result).await;
    assert!(answer.to_string().contains("outbox_not_found"), "{answer}");
    for bad in [
        json!({"limit": 0, "lease_ms": 30000}),
        json!({"limit": 21, "lease_ms": 30000}),
        json!({"limit": 10, "lease_ms": 1}),
    ] {
        let path = format!("{base}/outbox/claim");
        assert_eq!(call(post.clone(), &path, Some(&token), &bad).await.0, 422);
    }

    let owner = session_for(&world.db, world.owner, 0).await;
    let get = reqwest::Method::GET;
    for path in [
        "/api/v1/inbox",
        "/api/v1/projects",
        "/api/v1/owner-channel/binding",
    ] {
        let (status, _) = call(get.clone(), path, Some(&token), &Value::Null).await;
        assert!(matches!(status, 401 | 403), "{path}: {status}");
    }
    // The same paths exist for the owner's session, so the refusal is about the credential.
    let response = within(
        client
            .get(format!("{}/api/v1/inbox", world.api_url))
            .header("cookie", owner.cookie)
            .send(),
    )
    .await
    .expect("request");
    assert_eq!(response.status().as_u16(), 200);
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log").extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn sentinel_secret_never_in_messages() {
    const SENTINEL: &str = "SENTINEL-7f3a9c2b-do-not-send";
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::info!("capture-probe");

    let world = setup().await;
    let (run, step) = world.waiting_step("Plain title").await;
    let db = &world.db;
    let at = world.clock.now();
    within(
        sqlx::query("UPDATE olympus.task SET brief = $1")
            .bind(json!({"secret": SENTINEL}))
            .execute(&db.admin),
    )
    .await
    .expect("sentinel brief");
    let payload = json!({"note": SENTINEL});
    seed::history(
        db,
        &run,
        Some(step),
        "waiting",
        "system",
        payload.clone(),
        at,
    )
    .await;
    let project = seed::project(db, &world.clock).await;
    let done = seed::run(db, project, "Done title", "succeeded", None, at).await;
    seed::history(db, &done, None, "succeeded", "system", payload, at).await;
    seed::failed_ci(db, &done, SENTINEL, at).await;
    let url = format!("https://github.example/{SENTINEL}/pull/7");
    seed::pull_request(db, &done, 7, &url, at).await;

    world.fake.fail_next("sendMessage", Failure::Server, 1);
    world
        .fake
        .fail_next("sendMessage", Failure::DropConnection, 1);
    for _ in 0..3 {
        world.cycle().await;
        world.clock.advance(chrono::Duration::seconds(60));
    }
    seed::approve(db, &run, step, world.clock.now()).await;
    world.cycle().await;

    let messages = world.fake.messages();
    assert_eq!(messages.len(), 4, "{messages:?}");
    let mut visible = format!("{messages:?}{:?}", world.fake.answered_callbacks());
    visible.push_str(&format!("{:?}", world.fake.calls()));
    let logged = String::from_utf8_lossy(&log.0.lock().expect("log")).into_owned();
    assert!(logged.contains("capture-probe"), "nothing was captured");
    for secret in [SENTINEL, FakeBotApi::TOKEN] {
        assert!(!visible.contains(secret), "{visible}");
        assert!(!logged.contains(secret), "a secret is in the log");
    }
}

#[tokio::test]
async fn no_parse_mode_is_ever_sent() {
    let world = setup().await;
    let (run, step) = world.waiting_step("*bold* <b>title</b> _x_").await;
    world.fake.push_text(USER, USER, "hello");
    world.cycle().await;
    seed::approve(&world.db, &run, step, world.clock.now()).await;
    world.cycle().await;
    assert!(!world.fake.calls_of("sendMessage").is_empty());
    assert!(!world.fake.calls_of("editMessageText").is_empty());
    for call in world.fake.calls() {
        assert_eq!(call.params.get("parse_mode"), None, "{call:?}");
    }
}

#[tokio::test]
async fn high_priority_delivered_within_60s() {
    let world = setup().await;
    let decided = world.clock.now();
    world.waiting_step("Urgent").await;
    world.clock.advance(chrono::Duration::seconds(1));
    for _ in 0..60 {
        world.cycle().await;
        if !world.fake.messages().is_empty() {
            break;
        }
    }
    assert_eq!(world.notices("Decision needed").len(), 1);
    let elapsed = world.clock.now() - decided;
    assert!(elapsed <= chrono::Duration::seconds(60), "{elapsed}");
}

#[tokio::test]
async fn open_long_poll_does_not_block_delivery() {
    let world = setup().await;
    world.fake.hold_get_updates(true);
    let gateway = world.new_gateway(None);
    let observe = async {
        eventually("the long poll", || world.fake.is_polling()).await;
        world.waiting_step("While polling").await;
        world.project().await;
        eventually("the delivery", || !world.fake.messages().is_empty()).await;
        assert!(world.fake.is_polling(), "the long poll is still open");
    };
    within(async {
        tokio::select! {
            _ = gateway.run(std::future::pending()) => panic!("the gateway stopped"),
            () = observe => {}
        }
    })
    .await;
}

#[tokio::test]
async fn foreign_webhook_alarms_and_pauses_polling() {
    let world = setup().await;
    world
        .fake
        .set_webhook_url("https://other.example/hook/secret-path");
    world.poll().await;
    assert_eq!(
        world.channel().await,
        (
            "degraded".to_owned(),
            Some("foreign_webhook".to_owned()),
            Some("other.example".to_owned())
        )
    );
    assert!(world.fake.calls_of("getUpdates").is_empty());
    world.fake.set_webhook_url("");
    world.clock.advance(chrono::Duration::seconds(300));
    world.poll().await;
    assert_eq!(health(&world).await, channel("ok", None));
    assert!(!world.fake.calls_of("getUpdates").is_empty());
}

#[tokio::test]
async fn webhook_rechecked_after_interval() {
    let world = setup().await;
    world.poll().await;
    world.clock.advance(chrono::Duration::seconds(299));
    world.poll().await;
    assert_eq!(world.fake.calls_of("getWebhookInfo").len(), 1);
    world.fake.set_webhook_url("https://other.example/hook");
    world.clock.advance(chrono::Duration::seconds(1));
    world.poll().await;
    assert_eq!(world.fake.calls_of("getWebhookInfo").len(), 2);
    assert_eq!(
        health(&world).await,
        channel("degraded", Some("foreign_webhook"))
    );
}

#[tokio::test]
async fn finished_ci_failed_and_pr_opened_are_sent_low() {
    let world = setup().await;
    let db = &world.db;
    let at = world.clock.now();
    let project = seed::project(db, &world.clock).await;
    let done = seed::run(db, project, "Finished work", "succeeded", None, at).await;
    let open = seed::run(db, project, "Open work", "running", None, at).await;
    seed::failed_ci(db, &open, "note", at).await;
    seed::pull_request(db, &open, 7, "https://github.example/acme/app/pull/7", at).await;
    world.cycle().await;

    let rows = world.outbox_json().await;
    assert_eq!(rows.len(), 3, "{rows:?}");
    for row in &rows {
        assert_eq!(row["priority"], "low", "{row}");
        assert_eq!(row["state"], "delivered", "{row}");
    }
    for start in [
        format!("Task finished · {}\nFinished work", done.task_key),
        format!("CI failed · {}\nOpen work", open.task_key),
        format!("Pull request opened · {}\nPR #7", open.task_key),
    ] {
        assert_eq!(world.notices(&start).len(), 1, "{start}");
    }
}
