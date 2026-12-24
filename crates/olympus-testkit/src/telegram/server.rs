//! The Bot API methods the fake answers.

use std::{sync::Arc, time::Duration};

use axum::{
    body::{Body, Bytes},
    extract::State,
    http::{Method, StatusCode, Uri, header},
    response::Response,
};
use serde_json::{Value, json};

use super::{Call, DATE, Failure, FakeBotApi, SentMessage, Shared};

const LONG_POLL_CAP: Duration = Duration::from_millis(200);

fn reply(status: u16, body: Value) -> Response {
    Response::builder()
        .status(StatusCode::from_u16(status).expect("status"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("response")
}

fn ok(result: Value) -> Response {
    reply(200, json!({"ok": true, "result": result}))
}

fn refuse(status: u16, description: &str) -> Response {
    reply(
        status,
        json!({"ok": false, "error_code": status, "description": description}),
    )
}

fn injected(failure: Failure) -> Response {
    match failure {
        Failure::TooManyRequests { retry_after } => reply(
            429,
            json!({"ok": false, "error_code": 429,
                "description": format!("Too Many Requests: retry after {retry_after}"),
                "parameters": {"retry_after": retry_after}}),
        ),
        Failure::Forbidden => refuse(403, "Forbidden: bot was blocked by the user"),
        Failure::Server => refuse(500, "Internal Server Error"),
        Failure::NotModified => refuse(400, "Bad Request: message is not modified"),
        Failure::DropConnection => {
            Response::new(Body::from_stream(futures::stream::iter([Err::<
                Bytes,
                std::io::Error,
            >(
                std::io::Error::other("connection dropped"),
            )])))
        }
    }
}

/// The inline keyboard of a request, or `None` when Telegram would refuse it.
fn keyboard(params: &Value) -> Option<Value> {
    let rows = match &params["reply_markup"]["inline_keyboard"] {
        Value::Null => return Some(json!([])),
        rows => rows.clone(),
    };
    for row in rows.as_array()? {
        for button in row.as_array()? {
            if let Some(url) = button.get("url")
                && !url.as_str()?.starts_with("https://")
            {
                return None;
            }
            if let Some(data) = button.get("callback_data")
                && data.as_str()?.len() > 64
            {
                return None;
            }
        }
    }
    Some(rows)
}

fn valid_text(params: &Value) -> Option<String> {
    let text = params["text"].as_str()?;
    (1..=4096)
        .contains(&text.chars().count())
        .then(|| text.to_owned())
}

/// Marks the long poll as finished, also when the client goes away.
struct Polling(Arc<Shared>);

impl Drop for Polling {
    fn drop(&mut self) {
        self.0.lock().polling = false;
    }
}

async fn get_updates(shared: Arc<Shared>, params: &Value) -> Response {
    {
        let mut inner = shared.lock();
        if inner.polling {
            return refuse(
                409,
                "Conflict: terminated by other getUpdates request; make sure that only one bot instance is running",
            );
        }
        inner.polling = true;
    }
    let _polling = Polling(shared.clone());
    let mut held = shared.held.subscribe();
    let _ = held.wait_for(|held| !*held).await;
    let pushed = shared.pushed.notified();
    let empty = {
        let mut inner = shared.lock();
        if let Some(offset) = params["offset"].as_i64() {
            inner.confirmed_offset = inner.confirmed_offset.max(offset);
            let redelivered = inner.redelivered.clone();
            inner
                .pending
                .retain(|id| *id >= offset || redelivered.contains(id));
        }
        inner.pending.is_empty()
    };
    if empty && params["timeout"].as_i64().unwrap_or(0) > 0 {
        let _ = tokio::time::timeout(LONG_POLL_CAP, pushed).await;
    }
    let mut inner = shared.lock();
    let updates: Vec<Value> = inner
        .pending
        .iter()
        .map(|id| inner.all[id].clone())
        .collect();
    let sent_again: Vec<i64> = inner.redelivered.iter().copied().collect();
    for id in sent_again {
        inner.pending.remove(&id);
    }
    inner.redelivered.clear();
    ok(Value::Array(updates))
}

pub(super) async fn route(
    State(shared): State<Arc<Shared>>,
    http: Method,
    uri: Uri,
    body: Bytes,
) -> Response {
    let Some((token, method)) = uri
        .path()
        .strip_prefix("/bot")
        .and_then(|rest| rest.split_once('/'))
    else {
        return refuse(404, "Not Found");
    };
    if token != FakeBotApi::TOKEN {
        return refuse(401, "Unauthorized");
    }
    let params: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let failure = {
        let mut inner = shared.lock();
        inner.calls.push(Call {
            method: method.to_owned(),
            params: params.clone(),
        });
        inner
            .failures
            .get_mut(method)
            .filter(|queued| !queued.is_empty())
            .map(|queued| queued.remove(0))
    };
    if let Some(failure) = failure {
        return injected(failure);
    }
    if http != Method::POST {
        return refuse(404, "Not Found");
    }
    match method {
        "getUpdates" => get_updates(shared, &params).await,
        "getWebhookInfo" => ok(json!({"url": shared.lock().webhook_url,
            "has_custom_certificate": false, "pending_update_count": 0})),
        "sendMessage" => {
            let mut held = shared.sends_held.subscribe();
            let _ = held.wait_for(|held| !*held).await;
            let (Some(chat_id), Some(text), Some(buttons)) = (
                params["chat_id"].as_i64(),
                valid_text(&params),
                keyboard(&params),
            ) else {
                return refuse(400, "Bad Request");
            };
            let mut inner = shared.lock();
            inner.next_message_id += 1;
            let message_id = inner.next_message_id;
            inner.messages.push(SentMessage {
                chat_id,
                message_id,
                text: text.clone(),
                buttons,
                edits: Vec::new(),
            });
            ok(
                json!({"message_id": message_id, "chat": {"id": chat_id, "type": "private"},
                "date": DATE, "text": text}),
            )
        }
        "editMessageText" => {
            let (Some(chat_id), Some(message_id), Some(text), Some(buttons)) = (
                params["chat_id"].as_i64(),
                params["message_id"].as_i64(),
                valid_text(&params),
                keyboard(&params),
            ) else {
                return refuse(400, "Bad Request");
            };
            let mut inner = shared.lock();
            let Some(message) = inner
                .messages
                .iter_mut()
                .find(|m| m.chat_id == chat_id && m.message_id == message_id)
            else {
                return refuse(400, "Bad Request: message to edit not found");
            };
            if message.current_text() == text && *message.current_buttons() == buttons {
                return refuse(400, "Bad Request: message is not modified");
            }
            message.edits.push((text.clone(), buttons));
            ok(
                json!({"message_id": message_id, "chat": {"id": chat_id, "type": "private"},
                "date": DATE, "text": text}),
            )
        }
        "answerCallbackQuery" => {
            shared.lock().callbacks.push(params);
            ok(Value::Bool(true))
        }
        _ => refuse(404, "Not Found"),
    }
}
