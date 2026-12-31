//! AC-16 free-text intake over HTTP (portfolio-expansion T18).

#[path = "task_intake/support.rs"]
#[allow(dead_code)]
mod support;

use std::sync::Arc;

use axum::http::StatusCode;
use olympus_app::tasks::{ClaimedAnalysis, TaskIntakeStore};
use olympus_domain::tasks::{AnalystOutput, BriefPatch, FailureCode};
use olympus_platform::clock::SystemClock;
use olympus_postgres::PgTaskIntakeStore;
use olympus_testkit::new_id;
use serde_json::{Value, json};
use support::{OBSERVER, OWNER, World, field_names, refusal};

fn key() -> String {
    new_id().to_string()
}

fn store(w: &World) -> PgTaskIntakeStore {
    PgTaskIntakeStore::new(w.db.app.clone(), Arc::new(SystemClock))
}

/// The analyst leases the oldest queued analysis.
async fn claim(w: &World) -> ClaimedAnalysis {
    // A refused request drops its transaction and sqlx rolls it back afterwards. Until then the
    // claim skips the locked task, so the analyst polls again, as its worker does.
    for _ in 0..500 {
        let claimed = store(w).claim_next().await.expect("claim the analysis");
        if let Some(claimed) = claimed {
            return claimed;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("an analysis is queued")
}

/// The analyst returns `output` for the oldest queued analysis.
async fn analyst(w: &World, output: AnalystOutput) {
    let claim = claim(w).await;
    store(w)
        .complete(claim.scope, claim.attempt, claim.lease, output)
        .await
        .expect("complete the analysis");
}

/// The analyst reports a failure for the oldest queued analysis.
async fn analyst_fails(w: &World, code: FailureCode) {
    let claim = claim(w).await;
    store(w)
        .fail(claim.scope, claim.attempt, claim.lease, code)
        .await
        .expect("fail the analysis");
}

fn output(
    expected: Option<&str>,
    criteria: Option<&[&str]>,
    question: Option<&str>,
) -> AnalystOutput {
    AnalystOutput {
        schema_version: 1,
        patch: BriefPatch {
            title: None,
            notes: None,
            expected_result: expected.map(str::to_owned),
            acceptance_criteria: criteria
                .map(|items| items.iter().map(|item| (*item).to_owned()).collect()),
        },
        question: question.map(str::to_owned),
    }
}

/// An owner request under the main project.
async fn owner(
    w: &World,
    method: &str,
    tail: &str,
    key: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    w.request(method, &w.path(tail), Some(OWNER), key, body.to_string())
        .await
}

/// An observer request under the main project.
async fn observer(
    w: &World,
    method: &str,
    tail: &str,
    key: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    w.request(method, &w.path(tail), Some(OBSERVER), key, body.to_string())
        .await
}

/// An owner request under the other project, where the task does not live.
async fn other_project(
    w: &World,
    method: &str,
    tail: &str,
    key: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let uri = format!("/api/v1/projects/{}{tail}", w.other);
    w.request(method, &uri, Some(OWNER), key, body.to_string())
        .await
}

async fn submit(w: &World, text: &str, key: &str) -> (StatusCode, Value) {
    owner(
        w,
        "POST",
        "/tasks/free-text",
        Some(key),
        json!({ "text": text }),
    )
    .await
}

/// Submits free text and returns `(task id, job id)`.
async fn submitted(w: &World, text: &str) -> (String, String) {
    let (status, body) = submit(w, text, &key()).await;
    assert_eq!(status, StatusCode::CREATED, "submit {text}: {body}");
    let task = body["task"]["id"].as_str().expect("task id").to_owned();
    let job = body["intake"]["active_job"]["id"]
        .as_str()
        .expect("the initial analysis job")
        .to_owned();
    (task, job)
}

async fn intake(w: &World, task: &str) -> (StatusCode, Value) {
    owner(w, "GET", &format!("/tasks/{task}/intake"), None, json!({})).await
}

#[tokio::test]
async fn free_text_api_create_replay_and_original_text() {
    let w = World::new().await;
    let original = "  Fix login\nUsers see a blank page after sign in.  ";

    for bad_key in [None, Some("bad key"), Some("1234")] {
        let response = owner(
            &w,
            "POST",
            "/tasks/free-text",
            bad_key,
            json!({ "text": original }),
        )
        .await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{bad_key:?}");
    }

    let long = "a".repeat(8001);
    for text in ["", "   \n\t ", "Fix\u{0}login", long.as_str()] {
        let response = submit(&w, text, &key()).await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{text:?}");
        assert_eq!(field_names(&response.1), ["text"], "{text:?}");
    }
    assert_eq!(
        w.count("task").await,
        0,
        "a refused submission creates nothing"
    );

    let first_key = key();
    let (status, created) = submit(&w, original, &first_key).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let task = &created["task"];
    assert_eq!(task["state"], "draft");
    assert_eq!(task["title"], "Fix login");
    assert_eq!(task["revision"], 1);
    let id = task["id"].as_str().expect("task id").to_owned();
    assert_eq!(created["intake"]["source_text"], original);
    assert_eq!(created["intake"]["status"], "processing");
    let job = created["intake"]["active_job"]["id"].clone();
    assert!(!job.is_null(), "{created}");

    let (status, replay) = submit(&w, original, &first_key).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "a replay answers 201: {replay}"
    );
    assert_eq!(replay["task"]["id"], id);
    assert_eq!(replay["intake"]["source_text"], original);
    assert_eq!(replay["intake"]["active_job"]["id"], job);
    assert_eq!(w.count("task").await, 1);
    assert_eq!(w.count("task_intake_job").await, 1);

    let response = submit(&w, "Something else", &first_key).await;
    assert_eq!(refusal(&response), (409, "intake_conflict"));
    let (status, read) = intake(&w, &id).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["source_text"], original);
    assert_eq!(read["status"], "processing");

    let longest = "a".repeat(8000);
    let (status, body) = submit(&w, &longest, &key()).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "8000 characters are accepted: {body}"
    );
    assert_eq!(w.count("task").await, 2);

    let (status, structured) = w.post("/tasks", json!({ "title": "Structured" })).await;
    assert_eq!(status, StatusCode::CREATED, "{structured}");
    assert_eq!(structured["task"]["state"], "draft");
    let plain = structured["task"]["id"]
        .as_str()
        .expect("task id")
        .to_owned();
    let (status, _) = intake(&w, &plain).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a task without free-text intake"
    );
}

#[tokio::test]
async fn free_text_api_thread_reply_and_mention_scope() {
    let w = World::new().await;
    let (task, _) = submitted(&w, "Reset password").await;
    analyst(
        &w,
        output(None, None, Some("Which email provider should send it?")),
    )
    .await;

    let (status, read) = intake(&w, &task).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["status"], "awaiting_reply");
    let thread = &read["threads"][0];
    let thread_id = thread["id"].as_str().expect("thread id").to_owned();
    assert_eq!(thread["state"], "open");
    let question = &thread["messages"][0];
    assert_eq!(question["author_kind"], "analyst");
    assert!(question["author_id"].is_null(), "{read}");
    assert_eq!(question["text"], "Which email provider should send it?");
    let question_id = question["id"].clone();

    let (status, feed) = owner(&w, "GET", "/tasks/intake-mentions", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    let items = feed["items"].as_array().expect("mention items");
    assert_eq!(items.len(), 1, "{feed}");
    assert_eq!(items[0]["task_id"], task);
    assert_eq!(items[0]["thread_id"], thread_id);
    assert_eq!(items[0]["message_id"], question_id);
    let mention = items[0]["id"].as_str().expect("mention id").to_owned();

    let reply_tail = format!("/tasks/{task}/intake/threads/{thread_id}/replies");
    let reply_key = key();
    let reply_body = json!({ "text": "Use the SendGrid account" });
    let (status, reply) = owner(
        &w,
        "POST",
        &reply_tail,
        Some(reply_key.as_str()),
        reply_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{reply}");
    assert_eq!(reply["message"]["author_kind"], "owner");
    assert_eq!(reply["message"]["text"], "Use the SendGrid account");
    assert!(reply["message"]["author_id"].is_string(), "{reply}");
    assert!(reply["job_id"].is_string(), "{reply}");
    let reply_message = reply["message"]["id"].clone();
    let reply_job = reply["job_id"].clone();

    let (status, replay) = owner(
        &w,
        "POST",
        &reply_tail,
        Some(reply_key.as_str()),
        reply_body,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "a replay answers 202: {replay}"
    );
    assert_eq!(replay["message"]["id"], reply_message);
    assert_eq!(replay["job_id"], reply_job);
    assert_eq!(
        w.count("task_intake_message").await,
        2,
        "one question, one owner reply"
    );

    let response = owner(
        &w,
        "POST",
        &reply_tail,
        Some(key().as_str()),
        json!({ "text": "" }),
    )
    .await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(field_names(&response.1), ["text"]);
    let response = owner(
        &w,
        "POST",
        &reply_tail,
        Some(key().as_str()),
        json!({ "text": "a".repeat(4001) }),
    )
    .await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(
        w.count("task_intake_message").await,
        2,
        "a refused reply changes nothing"
    );

    let (status, read) = intake(&w, &task).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["active_job"]["id"], reply_job);
    assert_eq!(
        read["threads"][0]["messages"].as_array().map(Vec::len),
        Some(2),
        "{read}"
    );
    assert_eq!(read["threads"][0]["messages"][1]["author_kind"], "owner");

    let read_tail = format!("/tasks/intake-mentions/{mention}/read");
    for _ in 0..2 {
        let response = owner(&w, "POST", &read_tail, None, json!({})).await;
        assert_eq!(response.0, StatusCode::NO_CONTENT, "{:?}", response.1);
    }
    let (status, feed) = owner(&w, "GET", "/tasks/intake-mentions", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{feed}");
    assert_eq!(feed["items"], json!([]), "a read mention leaves the feed");

    // Mismatched and cross-project IDs are all 404.
    let (other, _) = submitted(&w, "Other work").await;
    let response = owner(
        &w,
        "POST",
        &format!("/tasks/{other}/intake/threads/{thread_id}/replies"),
        Some(key().as_str()),
        json!({ "text": "wrong task" }),
    )
    .await;
    assert_eq!(
        response.0,
        StatusCode::NOT_FOUND,
        "a thread of another task: {:?}",
        response.1
    );
    let response = owner(
        &w,
        "POST",
        &format!("/tasks/{task}/intake/threads/{}/replies", new_id()),
        Some(key().as_str()),
        json!({ "text": "unknown thread" }),
    )
    .await;
    assert_eq!(response.0, StatusCode::NOT_FOUND, "{:?}", response.1);
    let response =
        other_project(&w, "GET", &format!("/tasks/{task}/intake"), None, json!({})).await;
    assert_eq!(
        response.0,
        StatusCode::NOT_FOUND,
        "a task of another project: {:?}",
        response.1
    );
    let response = other_project(
        &w,
        "POST",
        &reply_tail,
        Some(key().as_str()),
        json!({ "text": "cross project" }),
    )
    .await;
    assert_eq!(response.0, StatusCode::NOT_FOUND, "{:?}", response.1);
    let response = owner(
        &w,
        "POST",
        &format!("/tasks/intake-mentions/{}/read", new_id()),
        None,
        json!({}),
    )
    .await;
    assert_eq!(response.0, StatusCode::NOT_FOUND, "{:?}", response.1);

    // Observers get 403 on every intake write and read, and change nothing.
    let observer_key = key();
    let before = (
        w.count("task").await,
        w.count("task_intake_message").await,
        w.count("task_intake_job").await,
    );
    let response = observer(&w, "GET", &format!("/tasks/{task}/intake"), None, json!({})).await;
    assert_eq!(refusal(&response), (403, "forbidden"), "observer read");
    let response = observer(
        &w,
        "POST",
        &reply_tail,
        Some(observer_key.as_str()),
        json!({ "text": "observer reply" }),
    )
    .await;
    assert_eq!(refusal(&response), (403, "forbidden"), "observer reply");
    let response = observer(
        &w,
        "POST",
        "/tasks/free-text",
        Some(observer_key.as_str()),
        json!({ "text": "observer intake" }),
    )
    .await;
    assert_eq!(refusal(&response), (403, "forbidden"), "observer intake");
    let response = observer(&w, "GET", "/tasks/intake-mentions", None, json!({})).await;
    assert_eq!(
        refusal(&response),
        (403, "forbidden"),
        "observer mention feed"
    );
    let response = observer(&w, "POST", &read_tail, None, json!({})).await;
    assert_eq!(
        refusal(&response),
        (403, "forbidden"),
        "observer mention read"
    );
    let after = (
        w.count("task").await,
        w.count("task_intake_message").await,
        w.count("task_intake_job").await,
    );
    assert_eq!(after, before, "a refused observer write changes nothing");

    // The existing task summary stays readable to an observer; the nonmember is 404.
    let (status, summary) = observer(&w, "GET", &format!("/tasks/{task}"), None, json!({})).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the summary stays readable: {summary}"
    );
    let response = w
        .request(
            "GET",
            &format!("/api/v1/projects/{}/tasks/{task}/intake", w.other),
            Some(OBSERVER),
            None,
            String::new(),
        )
        .await;
    assert_eq!(
        response.0,
        StatusCode::NOT_FOUND,
        "a nonmember: {:?}",
        response.1
    );
    let response = w
        .request(
            "GET",
            &w.path(&format!("/tasks/{task}/intake")),
            None,
            None,
            String::new(),
        )
        .await;
    assert_eq!(refusal(&response), (401, "unauthenticated"));
}

#[tokio::test]
async fn free_text_api_proposal_retry_and_closed_task() {
    let w = World::new().await;

    // Retry: a failed analysis is retried by its expected attempt, up to the attempt cap.
    let (failing, job) = submitted(&w, "Export report").await;
    analyst_fails(&w, FailureCode::Timeout).await;
    let (status, read) = intake(&w, &failing).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["status"], "failed");
    assert_eq!(read["active_job"]["attempt"], 1);
    assert_eq!(read["active_job"]["failure_code"], "timeout");

    let retry = format!("/tasks/{failing}/intake/jobs/{job}/retry");
    let (status, retried) = owner(&w, "POST", &retry, None, json!({ "expected_attempt": 1 })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{retried}");
    assert_eq!(retried["job_id"], job);
    assert_eq!(retried["attempt"], 2);
    let (status, again) = owner(&w, "POST", &retry, None, json!({ "expected_attempt": 1 })).await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "a repeat returns the created attempt: {again}"
    );
    assert_eq!(again["attempt"], 2);
    let response = owner(&w, "POST", &retry, None, json!({ "expected_attempt": 0 })).await;
    assert_eq!(
        refusal(&response),
        (409, "intake_conflict"),
        "an earlier attempt"
    );

    analyst_fails(&w, FailureCode::InvalidOutput).await;
    let (status, retried) = owner(&w, "POST", &retry, None, json!({ "expected_attempt": 2 })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{retried}");
    assert_eq!(retried["attempt"], 3);
    analyst_fails(&w, FailureCode::ProviderUnavailable).await;
    let (status, again) = owner(&w, "POST", &retry, None, json!({ "expected_attempt": 2 })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{again}");
    assert_eq!(again["attempt"], 3);
    let response = owner(&w, "POST", &retry, None, json!({ "expected_attempt": 3 })).await;
    assert_eq!(
        refusal(&response),
        (409, "intake_conflict"),
        "an exhausted retry"
    );
    let (_, read) = intake(&w, &failing).await;
    assert_eq!(read["status"], "failed");
    assert_eq!(read["active_job"]["failure_code"], "provider_unavailable");

    // Proposal: the owner edits the draft while its analysis is queued.
    let (task, _) = submitted(&w, "Reset password").await;
    let (status, edited) = owner(
        &w,
        "POST",
        &format!("/tasks/{task}/edit"),
        None,
        json!({
            "expected_revision": 1,
            "title": "Reset password",
            "brief": {
                "schema_version": 1,
                "expected_result": "Owner wording",
                "acceptance_criteria": ["Owner criterion"],
                "notes": ""
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    analyst(
        &w,
        output(
            Some("Analyst wording"),
            Some(&["Analyst criterion"]),
            Some("Which email provider?"),
        ),
    )
    .await;

    let (status, read) = intake(&w, &task).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["status"], "review_required");
    assert!(
        read["threads"].as_array().is_some_and(Vec::is_empty),
        "{read}"
    );
    let proposal = &read["proposal"];
    let proposal_id = proposal["id"].as_str().expect("proposal id").to_owned();
    assert_eq!(proposal["expected_revision"], 2, "{read}");
    let names: Vec<&str> = proposal["fields"]
        .as_array()
        .expect("proposal fields")
        .iter()
        .filter_map(|field| field["field"].as_str())
        .collect();
    assert!(names.contains(&"expected_result"), "{names:?}");
    assert!(
        proposal["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .any(|field| field["before"] == "Owner wording" && field["after"] == "Analyst wording"),
        "{read}"
    );

    let resolve = format!("/tasks/{task}/intake/proposals/{proposal_id}/resolve");
    let response = owner(
        &w,
        "POST",
        &resolve,
        None,
        json!({ "action": "apply", "expected_revision": 1 }),
    )
    .await;
    assert_eq!(refusal(&response), (409, "stale_task_revision"));
    assert_eq!(response.1["error"]["current_revision"], 2);

    let (status, applied) = owner(
        &w,
        "POST",
        &resolve,
        None,
        json!({ "action": "apply", "expected_revision": 2 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    assert_eq!(applied["task"]["revision"], 3);
    assert_eq!(
        applied["task"]["brief"]["expected_result"],
        "Analyst wording"
    );
    assert!(applied["intake"]["proposal"].is_null(), "{applied}");
    assert_eq!(applied["intake"]["status"], "awaiting_reply", "{applied}");

    let response = owner(
        &w,
        "POST",
        &resolve,
        None,
        json!({ "action": "dismiss", "expected_revision": 3 }),
    )
    .await;
    assert_eq!(
        refusal(&response),
        (409, "intake_conflict"),
        "a resolved proposal"
    );

    // Closed: queueing the task leaves draft, so the intake and its thread close.
    let (status, read) = intake(&w, &task).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    let thread_id = read["threads"][0]["id"]
        .as_str()
        .expect("thread id")
        .to_owned();
    let (status, queued) = owner(
        &w,
        "POST",
        &format!("/tasks/{task}/queue"),
        None,
        json!({ "priority": 3 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{queued}");
    assert_eq!(queued["task"]["state"], "backlog");

    let (status, read) = intake(&w, &task).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["status"], "closed");
    assert!(read["active_job"].is_null(), "{read}");
    assert_eq!(read["threads"][0]["state"], "resolved", "{read}");

    let response = owner(
        &w,
        "POST",
        &format!("/tasks/{task}/intake/threads/{thread_id}/replies"),
        Some(key().as_str()),
        json!({ "text": "too late" }),
    )
    .await;
    assert_eq!(
        refusal(&response),
        (409, "intake_conflict"),
        "a closed thread"
    );
}
