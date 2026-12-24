//! The five Bot API methods the gateway uses. No request sets a parse mode, and no error holds
//! the request URL, which contains the token.

use std::time::Duration;

use async_trait::async_trait;
use olympus_app::owner_channel::{BotApi, BotError, Polled};
use olympus_domain::owner_channel::{InboundKind, InboundUpdate, ReplyButton};
use reqwest::{Client, Proxy};
use serde_json::{Value, json};

use super::TelegramSettings;

const LIMIT: Duration = Duration::from_secs(30);
/// Added to the long-poll timeout, so that Telegram answers first.
const POLL_MARGIN: Duration = Duration::from_secs(10);
const UNCHANGED: &str = "message is not modified";
const MAX_TEXT_CHARS: usize = 4_096;

pub struct HttpBotApi {
    http: Client,
    base: String,
}

impl HttpBotApi {
    pub fn new(settings: &TelegramSettings) -> Result<Self, reqwest::Error> {
        let mut http = super::client();
        if let Some(proxy) = &settings.proxy_url {
            http = http.proxy(Proxy::all(proxy)?);
        }
        Ok(Self {
            http: http.build()?,
            base: format!("{}/bot{}", settings.api_base, settings.bot_token),
        })
    }

    /// The `result` of a successful call.
    async fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, BotError> {
        let response = self
            .http
            .post(format!("{}/{method}", self.base))
            .timeout(limit)
            .json(&params)
            .send()
            .await
            .map_err(|_| BotError::Transport)?;
        let status = response.status().as_u16();
        let body = response.json::<Value>().await;
        match status {
            200 => {
                let mut body = body.map_err(|_| BotError::Transport)?;
                Ok(body["result"].take())
            }
            400 => Err(
                if body.ok().is_some_and(|body| {
                    body["description"]
                        .as_str()
                        .is_some_and(|text| text.contains(UNCHANGED))
                }) {
                    BotError::NotModified
                } else {
                    BotError::BadRequest
                },
            ),
            403 => Err(BotError::Forbidden),
            409 => Err(BotError::Conflict),
            429 => Err(BotError::RetryAfter(
                body.ok()
                    .and_then(|body| body["parameters"]["retry_after"].as_u64())
                    .unwrap_or(1),
            )),
            other => Err(BotError::Server(other)),
        }
    }
}

fn markup(params: &mut Value, buttons: &[Vec<ReplyButton>]) {
    let button = |button: &ReplyButton| match button {
        ReplyButton::Callback { text, data } => json!({ "text": text, "callback_data": data }),
        ReplyButton::Url { text, url } => json!({ "text": text, "url": url }),
    };
    if !buttons.is_empty() {
        let rows: Vec<Vec<Value>> = buttons
            .iter()
            .map(|row| row.iter().map(button).collect())
            .collect();
        params["reply_markup"] = json!({ "inline_keyboard": rows });
    }
}

fn display_name(from: &Value) -> String {
    let part = |key: &str| from[key].as_str().filter(|value| !value.is_empty());
    let full: Vec<&str> = [part("first_name"), part("last_name")]
        .into_iter()
        .flatten()
        .collect();
    if !full.is_empty() {
        full.join(" ")
    } else if let Some(name) = part("username") {
        format!("@{name}")
    } else {
        "Telegram user".to_owned()
    }
}

/// A message or a callback tap; every other kind is `None`.
fn inbound(update_id: i64, update: &Value) -> Option<InboundUpdate> {
    let (kind, event, message) = if let Some(message) = update.get("message") {
        (InboundKind::Message, message, message)
    } else {
        let callback = update.get("callback_query")?;
        (
            InboundKind::CallbackQuery,
            callback,
            callback.get("message")?,
        )
    };
    let callback = kind == InboundKind::CallbackQuery;
    let from = event.get("from")?;
    let chat = message.get("chat")?;
    Some(InboundUpdate {
        update_id,
        kind,
        from_user_id: from["id"].as_i64()?,
        chat_id: chat["id"].as_i64()?,
        chat_type: chat["type"].as_str()?.to_owned(),
        text: message["text"]
            .as_str()
            .filter(|_| !callback)
            .map(|text| text.chars().take(MAX_TEXT_CHARS).collect()),
        display_name: display_name(from),
        callback_data: event["data"].as_str().map(str::to_owned),
        callback_query_id: event["id"].as_str().map(str::to_owned),
        message_id: message["message_id"].as_i64(),
        reply_to_message_id: message["reply_to_message"]["message_id"].as_i64(),
        date: message["date"].as_i64().unwrap_or_default(),
    })
}

#[async_trait]
impl BotApi for HttpBotApi {
    async fn get_updates(
        &self,
        offset: Option<i64>,
        timeout_s: u64,
    ) -> Result<Vec<Polled>, BotError> {
        let mut params = json!({
            "timeout": timeout_s,
            "allowed_updates": ["message", "callback_query"],
        });
        if let Some(offset) = offset {
            params["offset"] = offset.into();
        }
        let limit = Duration::from_secs(timeout_s) + POLL_MARGIN;
        let result = self.call("getUpdates", params, limit).await?;
        result
            .as_array()
            .ok_or(BotError::Transport)?
            .iter()
            .map(|update| {
                let update_id = update["update_id"].as_i64().ok_or(BotError::Transport)?;
                Ok(Polled {
                    update_id,
                    inbound: inbound(update_id, update),
                })
            })
            .collect()
    }

    async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        buttons: &[Vec<ReplyButton>],
    ) -> Result<i64, BotError> {
        let mut params = json!({ "chat_id": chat_id, "text": text });
        markup(&mut params, buttons);
        let result = self.call("sendMessage", params, LIMIT).await?;
        result["message_id"].as_i64().ok_or(BotError::Transport)
    }

    async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        buttons: &[Vec<ReplyButton>],
    ) -> Result<(), BotError> {
        let mut params = json!({ "chat_id": chat_id, "message_id": message_id, "text": text });
        markup(&mut params, buttons);
        match self.call("editMessageText", params, LIMIT).await {
            Ok(_) | Err(BotError::NotModified) => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn answer_callback_query(
        &self,
        callback_query_id: &str,
        text: Option<&str>,
        show_alert: bool,
    ) -> Result<(), BotError> {
        let mut params = json!({
            "callback_query_id": callback_query_id,
            "show_alert": show_alert,
        });
        if let Some(text) = text {
            params["text"] = text.into();
        }
        self.call("answerCallbackQuery", params, LIMIT).await?;
        Ok(())
    }

    async fn webhook_url(&self) -> Result<String, BotError> {
        let result = self.call("getWebhookInfo", json!({}), LIMIT).await?;
        result["url"]
            .as_str()
            .map(str::to_owned)
            .ok_or(BotError::Transport)
    }
}
