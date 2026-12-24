//! The fake Bot API behaves like Telegram where the gateway depends on it.

use std::{future::Future, time::Duration};

use olympus_testkit::telegram::FakeBotApi;
use serde_json::{Value, json};

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .expect("deadline of 10 s exceeded")
}

async fn call(fake: &FakeBotApi, token: &str, method: &str, params: Value) -> (u16, Value) {
    let url = format!("{}/bot{token}/{method}", fake.base_url());
    within(async {
        let response = reqwest::Client::new()
            .post(url)
            .json(&params)
            .send()
            .await
            .expect("request");
        let status = response.status().as_u16();
        (status, response.json().await.expect("JSON envelope"))
    })
    .await
}

async fn bot(fake: &FakeBotApi, method: &str, params: Value) -> (u16, Value) {
    call(fake, FakeBotApi::TOKEN, method, params).await
}

#[tokio::test]
async fn rejects_oversized_input() {
    let fake = FakeBotApi::start().await;
    let button = |b: Value| json!({"inline_keyboard": [[b]]});
    for params in [
        json!({"chat_id": 1, "text": ""}),
        json!({"chat_id": 1, "text": "x".repeat(4097)}),
        json!({"chat_id": 1, "text": "x", "reply_markup": button(json!({"text": "a", "callback_data": "d".repeat(65)}))}),
        json!({"chat_id": 1, "text": "x", "reply_markup": button(json!({"text": "a", "url": "http://x.example"}))}),
    ] {
        assert_eq!(bot(&fake, "sendMessage", params).await.0, 400);
    }
    let (status, body) = bot(
        &fake,
        "sendMessage",
        json!({"chat_id": 1, "text": "x".repeat(4096)}),
    )
    .await;
    assert_eq!(status, 200);
    let id = body["result"]["message_id"].clone();
    let unchanged = json!({"chat_id": 1, "message_id": id, "text": "x".repeat(4096)});
    assert_eq!(bot(&fake, "editMessageText", unchanged).await.0, 400);
    let unknown = json!({"chat_id": 1, "message_id": 999, "text": "y"});
    assert_eq!(bot(&fake, "editMessageText", unknown).await.0, 400);
}

#[tokio::test]
async fn second_get_updates_conflicts() {
    let fake = FakeBotApi::start().await;
    fake.hold_get_updates(true);
    let first = bot(&fake, "getUpdates", json!({"timeout": 0}));
    let second = async {
        within(async {
            while !fake.is_polling() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        let second = bot(&fake, "getUpdates", json!({"timeout": 0})).await;
        fake.hold_get_updates(false);
        second
    };
    let (first, second) = within(async { tokio::join!(first, second) }).await;
    assert_eq!(first.0, 200);
    assert_eq!(second.0, 409);
}

#[tokio::test]
async fn offset_confirms_updates() {
    let fake = FakeBotApi::start().await;
    let one = fake.push_text(1, 1, "one");
    let two = fake.push_text(1, 1, "two");
    let ids = |body: Value| -> Vec<i64> {
        body["result"]
            .as_array()
            .expect("updates")
            .iter()
            .map(|u| u["update_id"].as_i64().expect("update_id"))
            .collect()
    };
    assert_eq!(ids(bot(&fake, "getUpdates", json!({})).await.1), [one, two]);
    assert_eq!(ids(bot(&fake, "getUpdates", json!({})).await.1), [one, two]);
    let rest = bot(&fake, "getUpdates", json!({"offset": two})).await;
    assert_eq!(ids(rest.1), [two]);
    assert_eq!(fake.confirmed_offset(), two);
}

#[tokio::test]
async fn wrong_token_and_unknown_method() {
    let fake = FakeBotApi::start().await;
    let wrong = call(&fake, "999:wrong", "getUpdates", json!({})).await;
    assert_eq!(wrong.0, 401);
    assert_eq!(wrong.1["ok"], false);
    assert_eq!(bot(&fake, "setWebhook", json!({})).await.0, 404);
    assert_eq!(fake.calls_of("setWebhook").len(), 1);
}
