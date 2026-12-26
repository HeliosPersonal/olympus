//! Delivery under stop requests and Telegram refusals.

use std::time::Duration;

use olympus_domain::clock::Clock;
use olympus_testkit::telegram::{Failure, seed};
use tokio::sync::oneshot;

use crate::support::*;

#[tokio::test]
async fn stop_during_a_send_still_reports_it() {
    let world = setup().await;
    world.waiting_step("In flight").await;
    world.project().await;
    world.fake.hold_send_message(true);
    let gateway = world.new_gateway(None);
    let (stopping, stopped) = oneshot::channel();
    let shutdown = async {
        eventually("the send", || {
            !world.fake.calls_of("sendMessage").is_empty()
        })
        .await;
        stopping.send(()).expect("the releaser waits");
    };
    let release = async {
        stopped.await.expect("the stop request");
        world.fake.hold_send_message(false);
    };
    within(async { tokio::join!(gateway.run(shutdown), release) }).await;

    assert_eq!(world.fake.messages().len(), 1);
    let rows = world.outbox_json().await;
    assert_eq!(rows[0]["state"], "delivered", "{rows:?}");
    let recorded = world
        .count("SELECT count(*) FROM olympus.telegram_message")
        .await;
    assert_eq!(recorded, 1);
}

#[tokio::test]
async fn unmodified_edit_counts_as_delivered() {
    let world = setup().await;
    let (run, step) = world.waiting_step("Edited before").await;
    world.cycle().await;
    seed::approve(&world.db, &run, step, world.clock.now()).await;
    world
        .fake
        .fail_next("editMessageText", Failure::NotModified, 1);
    world.cycle().await;
    let rows = world.outbox_json().await;
    let resolution = rows
        .iter()
        .find(|row| row["kind"] == "decision_resolved")
        .expect("resolution row");
    assert_eq!(resolution["state"], "delivered", "{resolution}");
    let open = world
        .count("SELECT count(*) FROM olympus.telegram_message WHERE resolved_at IS NULL")
        .await;
    assert_eq!(open, 0);
}

#[tokio::test]
async fn get_updates_rate_limit_waits_retry_after() {
    let world = setup().await;
    world
        .fake
        .fail_next("getUpdates", Failure::TooManyRequests { retry_after: 7 }, 1);
    world.poll().await;
    assert_eq!(world.slept(), [Duration::from_secs(7)]);
}

#[tokio::test]
async fn rate_limited_reply_is_sent_after_retry_after() {
    let world = setup().await;
    world.fake.push_text(USER, USER, "hello");
    world.fake.fail_next(
        "sendMessage",
        Failure::TooManyRequests { retry_after: 3 },
        1,
    );
    world.poll().await;
    assert_eq!(world.slept(), [Duration::from_secs(3)]);
    assert_eq!(world.fake.messages().len(), 1);
}

#[tokio::test]
async fn forbidden_reply_marks_channel_unavailable() {
    let world = setup().await;
    world.fake.push_text(USER, USER, "hello");
    world.fake.fail_next("sendMessage", Failure::Forbidden, 1);
    world.poll().await;
    let (state, reason, _) = world.channel().await;
    assert_eq!(
        (state.as_str(), reason.as_deref()),
        ("unavailable", Some("blocked_by_user"))
    );
}
