//! A Telegram Bot API on the loopback interface, and the execution state that owner
//! notifications are projected from.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{Method, StatusCode, Uri, header},
    response::Response,
};
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
};

const LONG_POLL_CAP: Duration = Duration::from_millis(200);
const DATE: i64 = 1_800_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    TooManyRequests { retry_after: u64 },
    Forbidden,
    Server,
    DropConnection,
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
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct FakeBotApi {
    shared: Arc<Shared>,
    base_url: String,
    server: JoinHandle<()>,
}

impl Drop for FakeBotApi {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl FakeBotApi {
    /// The only token the fake accepts.
    pub const TOKEN: &'static str = "123456:fake-bot-token-ABCDEFGHIJ";

    // reason: test harness boundary; dropping the fake aborts the task
    #[allow(clippy::disallowed_methods)]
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
        });
        let app = Router::new().fallback(route).with_state(shared.clone());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve the fake");
        });
        Self {
            shared,
            base_url,
            server,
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

async fn route(State(shared): State<Arc<Shared>>, http: Method, uri: Uri, body: Bytes) -> Response {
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

/// Execution state that the outbox projects, written as the fixture administrator.
pub mod seed {
    use chrono::{DateTime, Duration, Utc};
    use serde_json::{Value, json};
    use uuid::Uuid;

    use olympus_domain::{domain::actor::Actor, ids::MemberId, owner_channel::BindingState};
    use olympus_postgres::workflow::seed::create_project_with_default_workflow;

    use crate::{
        ManualClock, TestDb, fixtures::insert_task, new_id, owner_channel::insert_binding,
    };

    /// An active binding confirmed one hour before `now`.
    pub async fn bind(db: &TestDb, owner: MemberId, user_and_chat: i64, now: DateTime<Utc>) {
        insert_binding(
            db,
            owner,
            user_and_chat,
            user_and_chat,
            BindingState::Active,
        )
        .await;
        sqlx::query("UPDATE olympus.telegram_binding SET created_at = $1, confirmed_at = $1, updated_at = $1")
            .bind(now - Duration::hours(1))
            .execute(&db.admin)
            .await
            .expect("confirm binding fixture");
    }

    /// A project whose workflow has the human nodes `ask`, `prod` and `back`.
    #[derive(Debug, Clone, Copy)]
    pub struct Project {
        pub id: Uuid,
        pub revision: Uuid,
    }

    #[derive(Debug, Clone)]
    pub struct Run {
        pub id: Uuid,
        pub project_id: Uuid,
        pub task_key: String,
        pub title: String,
    }

    pub async fn project(db: &TestDb, clock: &ManualClock) -> Project {
        let slug = format!("p-{}", new_id().simple());
        let actor = Actor::Owner(MemberId::from_uuid(new_id()));
        let id = create_project_with_default_workflow(&db.app, clock, &slug, &slug, &actor)
            .await
            .expect("seed project");
        let graph = json!({"schema_version":1,"nodes":[
            {"key":"ask","kind":"human","title":"Clarify scope","role":null,"config":{}},
            {"key":"prod","kind":"human","title":"Approve release","role":null,"config":{"approval_scope":"production"}},
            {"key":"back","kind":"human","title":"Roll back","role":null,"config":{"approval_scope":"rollback"}}
        ],"edges":[]});
        let revision = new_id();
        sqlx::query("INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'notice_fixture',1,1,$3,decode(repeat('00',32),'hex'),'fixture',now())")
            .bind(revision)
            .bind(id.as_uuid())
            .bind(graph)
            .execute(&db.admin)
            .await
            .expect("seed workflow");
        Project {
            id: id.as_uuid(),
            revision,
        }
    }

    pub async fn run(
        db: &TestDb,
        project: Project,
        title: &str,
        status: &str,
        reason: Option<&str>,
        at: DateTime<Utc>,
    ) -> Run {
        let id = new_id();
        let task_key = format!("T-{}", id.simple());
        let task = insert_task(
            db,
            olympus_domain::ids::ProjectId(project.id),
            &task_key,
            title,
        )
        .await;
        sqlx::query("INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,status_reason,created_by,created_at,updated_at,finished_at) VALUES ($1,$2,$3,1,'{}',$4,repeat('a',40),'{}','{}','{}',1,$5::olympus.run_status,$6,'fixture',$7,$7,CASE WHEN $5 IN ('succeeded','failed','cancelled') THEN $7 END)")
            .bind(id)
            .bind(project.id)
            .bind(task.id.as_uuid())
            .bind(project.revision)
            .bind(status)
            .bind(reason)
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed run");
        Run {
            id,
            project_id: project.id,
            task_key,
            title: title.to_owned(),
        }
    }

    pub async fn step(
        db: &TestDb,
        run: &Run,
        node: &str,
        kind: &str,
        status: &str,
        at: DateTime<Utc>,
    ) -> Uuid {
        let id = new_id();
        sqlx::query("INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,status,wait_started_at,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,$5::olympus.node_kind,$6::olympus.step_status,CASE WHEN $6 = 'waiting' THEN $7::timestamptz END,$7,$7,$7)")
            .bind(id)
            .bind(run.project_id)
            .bind(run.id)
            .bind(node)
            .bind(kind)
            .bind(status)
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed step");
        id
    }

    pub async fn history(
        db: &TestDb,
        run: &Run,
        step: Option<Uuid>,
        to_status: &str,
        actor: &str,
        payload: Value,
        at: DateTime<Utc>,
    ) {
        sqlx::query("INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,'fixture.status.changed',1,$5,$6,$7,$8)")
            .bind(new_id())
            .bind(run.project_id)
            .bind(run.id)
            .bind(step)
            .bind(to_status)
            .bind(actor)
            .bind(payload)
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed history");
    }

    /// The owner approves a waiting step.
    pub async fn approve(db: &TestDb, run: &Run, step: Uuid, at: DateTime<Utc>) {
        sqlx::query("UPDATE olympus.step SET status = 'succeeded', updated_at = $2, finished_at = $2 WHERE id = $1")
            .bind(step)
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("approve step fixture");
        let actor = format!("owner:{}", new_id());
        history(db, run, Some(step), "succeeded", &actor, json!({}), at).await;
    }

    /// A failed CI check: a `ci` step with its attempt and receipt. `note` goes into the receipt
    /// detail and into a finding.
    pub async fn failed_ci(db: &TestDb, run: &Run, note: &str, at: DateTime<Utc>) -> Uuid {
        let step = step(db, run, "ci", "operation", "succeeded", at).await;
        let attempt = new_id();
        sqlx::query("INSERT INTO olympus.attempt (id,project_id,run_id,step_id,attempt_no,iteration,fencing_token,worker_id,status,started_at,finished_at) VALUES ($1,$2,$3,$4,1,0,1,'fixture','succeeded',$5,$5)")
            .bind(attempt)
            .bind(run.project_id)
            .bind(run.id)
            .bind(step)
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed attempt");
        sqlx::query("INSERT INTO olympus.step_receipt (id,project_id,run_id,step_id,attempt_id,fencing_token,outcome,detail,recorded_at) VALUES ($1,$2,$3,$4,$5,1,'succeeded',$6,$7)")
            .bind(new_id())
            .bind(run.project_id)
            .bind(run.id)
            .bind(step)
            .bind(attempt)
            .bind(json!({"ci_conclusion": "failure", "note": note}))
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed receipt");
        sqlx::query("INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,detail,created_at) SELECT $1,$2,$3,$4,'fixture',(enum_range(NULL::olympus.finding_severity))[1],'fixture',$5,$6")
            .bind(new_id())
            .bind(run.project_id)
            .bind(run.id)
            .bind(step)
            .bind(json!({"note": note}))
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed finding");
        step
    }

    pub async fn pull_request(
        db: &TestDb,
        run: &Run,
        number: i32,
        url: &str,
        at: DateTime<Utc>,
    ) -> Uuid {
        let id = new_id();
        sqlx::query("INSERT INTO olympus.pull_request (id,project_id,run_id,role,repository,number,url,head_ref,base_ref,head_sha,state,check_state,review_state,flagged_paths,flagged_head_sha,provider_updated_at,created_at,updated_at) VALUES ($1,$2,$3,'developer','acme/app',$4,$5,'olympus/fixture','main',repeat('a',40),'open','none','none','{}',repeat('a',40),$6,$6,$6)")
            .bind(id)
            .bind(run.project_id)
            .bind(run.id)
            .bind(number)
            .bind(url)
            .bind(at)
            .execute(&db.admin)
            .await
            .expect("seed pull request");
        id
    }

    pub async fn retry_timer(db: &TestDb, run: &Run, step: Uuid, due: DateTime<Utc>) {
        sqlx::query("INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,'retry',$5,$5)")
            .bind(new_id())
            .bind(run.project_id)
            .bind(run.id)
            .bind(step)
            .bind(due)
            .execute(&db.admin)
            .await
            .expect("seed timer");
    }
}
