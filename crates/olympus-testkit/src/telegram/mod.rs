//! A Telegram Bot API on the loopback interface, and the execution state that owner
//! notifications are projected from.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use axum::Router;
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, watch},
    task::JoinSet,
};

pub mod seed;
mod server;

const DATE: i64 = 1_800_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    TooManyRequests {
        retry_after: u64,
    },
    Forbidden,
    Server,
    DropConnection,
    /// The 400 Telegram answers for an edit that changes nothing.
    NotModified,
}

/// A message the fake accepted through `sendMessage`, with its later edits.
#[derive(Debug, Clone, PartialEq)]
pub struct SentMessage {
    pub chat_id: i64,
    pub message_id: i64,
    pub text: String,
    /// `reply_markup.inline_keyboard`, `[]` when absent.
    pub buttons: Value,
    /// `(text, inline_keyboard)` of each accepted edit.
    pub edits: Vec<(String, Value)>,
}

impl SentMessage {
    pub fn current_text(&self) -> &str {
        self.edits.last().map_or(&self.text, |edit| &edit.0)
    }
    pub fn current_buttons(&self) -> &Value {
        self.edits.last().map_or(&self.buttons, |edit| &edit.1)
    }
}

/// A request the fake received with a valid token.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub method: String,
    pub params: Value,
}

#[derive(Default)]
struct Inner {
    next_update_id: i64,
    next_message_id: i64,
    all: BTreeMap<i64, Value>,
    pending: BTreeSet<i64>,
    redelivered: BTreeSet<i64>,
    confirmed_offset: i64,
    polling: bool,
    webhook_url: String,
    failures: HashMap<String, Vec<Failure>>,
    messages: Vec<SentMessage>,
    callbacks: Vec<Value>,
    calls: Vec<Call>,
}

struct Shared {
    inner: Mutex<Inner>,
    pushed: Notify,
    held: watch::Sender<bool>,
    sends_held: watch::Sender<bool>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct FakeBotApi {
    shared: Arc<Shared>,
    base_url: String,
    /// Aborted when the fake is dropped.
    _server: JoinSet<()>,
}

impl FakeBotApi {
    /// The only token the fake accepts.
    pub const TOKEN: &'static str = "123456:fake-bot-token-ABCDEFGHIJ";

    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind a loopback port");
        let base_url = format!("http://{}", listener.local_addr().expect("bound address"));
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                next_update_id: 1000,
                next_message_id: 1,
                ..Inner::default()
            }),
            pushed: Notify::new(),
            held: watch::Sender::new(false),
            sends_held: watch::Sender::new(false),
        });
        let app = Router::new()
            .fallback(server::route)
            .with_state(shared.clone());
        let mut server = JoinSet::new();
        server.spawn(async move {
            axum::serve(listener, app).await.expect("serve the fake");
        });
        Self {
            shared,
            base_url,
            _server: server,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Queues a raw update and returns its `update_id`; a missing one is assigned.
    pub fn push_raw(&self, mut update: Value) -> i64 {
        let mut inner = self.shared.lock();
        let id = update["update_id"].as_i64().unwrap_or_else(|| {
            inner.next_update_id += 1;
            inner.next_update_id
        });
        update["update_id"] = json!(id);
        inner.all.insert(id, update);
        inner.pending.insert(id);
        drop(inner);
        self.shared.pushed.notify_waiters();
        id
    }

    fn message(&self, user_id: i64, chat_id: i64, chat_type: &str, text: &str) -> Value {
        let message_id = {
            let mut inner = self.shared.lock();
            inner.next_message_id += 1;
            inner.next_message_id
        };
        json!({
            "message_id": message_id,
            "from": {"id": user_id, "is_bot": false, "first_name": "Olena", "last_name": "Test"},
            "chat": {"id": chat_id, "type": chat_type},
            "date": DATE,
            "text": text,
        })
    }

    pub fn push_text(&self, user_id: i64, chat_id: i64, text: &str) -> i64 {
        let message = self.message(user_id, chat_id, "private", text);
        self.push_raw(json!({"message": message}))
    }

    pub fn push_group_message(&self, user_id: i64, chat_id: i64, text: &str) -> i64 {
        let message = self.message(user_id, chat_id, "group", text);
        self.push_raw(json!({"message": message}))
    }

    pub fn push_edited_message(&self, user_id: i64, chat_id: i64, text: &str) -> i64 {
        let message = self.message(user_id, chat_id, "private", text);
        self.push_raw(json!({"edited_message": message}))
    }

    pub fn push_callback(&self, user_id: i64, chat_id: i64, message_id: i64, data: &str) -> i64 {
        self.push_raw(json!({"callback_query": {
            "id": format!("callback-{message_id}-{data}"),
            "from": {"id": user_id, "is_bot": false, "first_name": "Olena", "last_name": "Test"},
            "message": {"message_id": message_id, "chat": {"id": chat_id, "type": "private"}, "date": DATE},
            "chat_instance": "fixture",
            "data": data,
        }}))
    }

    /// Returns an earlier update once more, whatever offset the next poll carries.
    pub fn redeliver(&self, update_id: i64) {
        let mut inner = self.shared.lock();
        assert!(inner.all.contains_key(&update_id), "unknown update");
        inner.pending.insert(update_id);
        inner.redelivered.insert(update_id);
        drop(inner);
        self.shared.pushed.notify_waiters();
    }

    pub fn fail_next(&self, method: &str, failure: Failure, times: usize) {
        self.shared
            .lock()
            .failures
            .entry(method.to_owned())
            .or_default()
            .extend(std::iter::repeat_n(failure, times));
    }

    /// An empty string removes the webhook.
    pub fn set_webhook_url(&self, url: &str) {
        self.shared.lock().webhook_url = url.to_owned();
    }

    /// While held, a `getUpdates` request stays open.
    pub fn hold_get_updates(&self, held: bool) {
        self.shared.held.send_replace(held);
    }

    /// While held, a `sendMessage` request is recorded as a call and stays unanswered.
    pub fn hold_send_message(&self, held: bool) {
        self.shared.sends_held.send_replace(held);
    }

    pub fn is_polling(&self) -> bool {
        self.shared.lock().polling
    }

    pub fn messages(&self) -> Vec<SentMessage> {
        self.shared.lock().messages.clone()
    }

    /// The parameters of each accepted `answerCallbackQuery`.
    pub fn answered_callbacks(&self) -> Vec<Value> {
        self.shared.lock().callbacks.clone()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.shared.lock().calls.clone()
    }

    pub fn calls_of(&self, method: &str) -> Vec<Value> {
        self.shared
            .lock()
            .calls
            .iter()
            .filter(|call| call.method == method)
            .map(|call| call.params.clone())
            .collect()
    }

    /// The highest `offset` received, 0 before the first one.
    pub fn confirmed_offset(&self) -> i64 {
        self.shared.lock().confirmed_offset
    }
}
