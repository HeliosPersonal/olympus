//! AC-12 task routes through `build_router_with_auth` (rust-core T12).

#[path = "task_intake/control.rs"]
mod control;
#[path = "task_intake/support.rs"]
mod support;

use axum::http::StatusCode;
use olympus_testkit::new_id;
use serde_json::{Value, json};
use support::{OBSERVER, OWNER, REVISION, World, brief, field_names, refusal};

fn keys(body: &Value) -> Vec<&str> {
    body["tasks"]
        .as_array()
        .map(|tasks| {
            tasks
                .iter()
                .filter_map(|t| t["task_key"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn create_from_sentence_makes_draft() {
    let w = World::new().await;
    let (status, body) = w.post("/tasks", json!({"title":"Fix login"})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let task = &body["task"];
    assert_eq!(task["state"], "draft");
    assert_eq!(task["task_key"], "T-1");
    assert_eq!(task["title"], "Fix login");
    assert_eq!(task["revision"], 1);
    assert_eq!(task["project_id"], w.main.to_string());
    assert_eq!(task["priority"], 3);
    assert!(task["queue_position"].is_null());
    assert!(task["latest_run"].is_null());
    assert_eq!(
        task["brief"],
        json!({"schema_version":1,"expected_result":"","acceptance_criteria":[],"notes":""})
    );
    for field in ["created_at", "updated_at"] {
        assert!(
            task[field].as_str().is_some_and(|at| at.contains('T')),
            "{field}: {task}"
        );
    }

    let response = w.post("/tasks", json!({"title":"a".repeat(201)})).await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(field_names(&response.1), ["title"]);
    assert_eq!(w.count("task").await, 1);
}

#[tokio::test]
async fn edit_to_structured_brief() {
    let w = World::new().await;
    let task = w.create("Fix login").await;
    let edit = format!("/tasks/{task}/edit");
    let input = json!({"expected_revision":1,"title":"Fix the login","brief":brief()});

    let (status, body) = w.post(&edit, input.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["revision"], 2);
    assert_eq!(body["task"]["title"], "Fix the login");
    assert_eq!(body["task"]["brief"], brief());
    assert_eq!(body["task"]["state"], "draft");

    let response = w.post(&edit, input).await;
    assert_eq!(refusal(&response), (409, "stale_task_revision"));
    assert_eq!(response.1["error"]["current_revision"], 2);

    let mut long = brief();
    long["acceptance_criteria"] = json!(vec!["criterion"; 21]);
    let response = w
        .post(
            &edit,
            json!({"expected_revision":2,"title":"Fix the login","brief":long}),
        )
        .await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(field_names(&response.1), ["brief.acceptance_criteria"]);

    let response = w
        .post(
            &format!("/tasks/{}/edit", new_id()),
            json!({"expected_revision":1,"title":"x","brief":brief()}),
        )
        .await;
    assert_eq!(refusal(&response), (404, "task_not_found"));
}

#[tokio::test]
async fn queue_requires_complete_brief() {
    let w = World::new().await;
    let task = w.create("Fix login").await;
    let queue = format!("/tasks/{task}/queue");

    let response = w.post(&queue, json!({"priority":2})).await;
    assert_eq!(refusal(&response), (422, "brief_incomplete"));

    let (status, body) = w
        .post(
            &format!("/tasks/{task}/edit"),
            json!({"expected_revision":1,"title":"Fix login","brief":brief()}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = w.post(&queue, json!({"priority":2})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["state"], "backlog");
    assert_eq!(body["task"]["priority"], 2);
    assert_eq!(body["task"]["queue_position"], 1000);

    let second = w.queued("Second", 2).await;
    let (status, body) = w
        .post(
            &format!("/tasks/{second}/queue"),
            json!({"priority":2,"before_task_id":task}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["queue_position"], 500);

    for (input, field) in [
        (json!({"priority":0}), "priority"),
        (json!({"priority":6}), "priority"),
        (
            json!({"priority":2,"before_task_id":new_id()}),
            "before_task_id",
        ),
    ] {
        let response = w.post(&queue, input.clone()).await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{input}");
        assert_eq!(field_names(&response.1), [field], "{input}");
    }
}

#[tokio::test]
async fn list_and_next_routes() {
    let w = World::new().await;
    let (status, body) = w.get("/tasks/next").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"task":null}));

    w.create("Fix login").await;
    let dark = w.queued("Add dark mode", 1).await;
    let page = w.queued("Login page", 2).await;

    for (query, expected) in [
        ("", vec!["T-1", "T-2", "T-3"]),
        ("?order=key", vec!["T-1", "T-2", "T-3"]),
        ("?order=backlog", vec!["T-2", "T-3", "T-1"]),
        ("?state=backlog", vec!["T-2", "T-3"]),
        ("?state=draft", vec!["T-1"]),
        ("?state=running", vec![]),
        ("?q=LOGIN", vec!["T-1", "T-3"]),
        ("?q=t-2", vec!["T-2"]),
        ("?q=", vec!["T-1", "T-2", "T-3"]),
        ("?limit=2", vec!["T-1", "T-2"]),
        ("?state=backlog&q=login&order=backlog&limit=1", vec!["T-3"]),
    ] {
        let (status, body) = w.get(&format!("/tasks{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body}");
        assert_eq!(keys(&body), expected, "{query}");
    }
    for query in [
        "?state=nope",
        "?order=nope",
        "?limit=0",
        "?limit=101",
        "?limit=x",
    ] {
        let response = w.get(&format!("/tasks{query}")).await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{query}");
    }

    let (status, body) = w.get("/tasks/next").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["id"], dark);
    let (status, body) = w
        .start(
            &dark,
            Some("next"),
            json!({"expected_task_revision":2,"source_revision":REVISION}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, body) = w.get("/tasks/next").await;
    assert_eq!(body["task"]["id"], page);
}

#[tokio::test]
async fn invalid_requests_are_422() {
    let w = World::new().await;
    let (task, run) = w.running("Fix login", "first").await;

    for reason in [String::new(), "r".repeat(501)] {
        let response = w
            .post(&format!("/runs/{run}/cancel"), json!({ "reason": reason }))
            .await;
        assert_eq!(refusal(&response), (422, "invalid_request"));
        assert_eq!(field_names(&response.1), ["reason"]);
    }

    let response = w.get(&format!("/tasks?q={}", "q".repeat(101))).await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(field_names(&response.1), ["q"]);

    let input = json!({"expected_task_revision":2,"source_revision":REVISION});
    for key in [None, Some("bad key")] {
        let response = w.start(&task, key, input.clone()).await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{key:?}");
        assert_eq!(
            response.1["error"]["fields"],
            json!([{"field":"Idempotency-Key","reason":"missing or invalid key"}]),
            "{key:?}"
        );
    }

    let tasks = w.path("/tasks");
    let response = w
        .request("POST", &tasks, Some(OWNER), None, "{".into())
        .await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    let response = w.post("/tasks", json!({"title":"a".repeat(262_144)})).await;
    assert_eq!(refusal(&response), (413, "payload_too_large"));

    let unknown = new_id();
    for (tail, code) in [
        ("/tasks/not-an-id".to_owned(), "task_not_found"),
        (format!("/tasks/{unknown}"), "task_not_found"),
    ] {
        let response = w.get(&tail).await;
        assert_eq!(refusal(&response), (404, code), "{tail}");
    }
    for (tail, body) in [
        (
            "/runs/not-an-id/cancel".to_owned(),
            json!({"reason":"stop"}),
        ),
        (format!("/runs/{unknown}/cancel"), json!({"reason":"stop"})),
        (
            format!("/runs/{unknown}/rerun"),
            json!({"node_key":"context"}),
        ),
    ] {
        let response = w.post(&tail, body).await;
        assert_eq!(refusal(&response), (404, "run_not_found"), "{tail}");
    }
    let missing = format!("/api/v1/projects/{unknown}/tasks");
    let response = w
        .request(
            "POST",
            &missing,
            Some(OWNER),
            None,
            json!({"title":"x"}).to_string(),
        )
        .await;
    assert_eq!(refusal(&response), (404, "project_not_found"));
}

#[tokio::test]
async fn observer_cannot_write_tasks() {
    let w = World::new().await;
    let (task, run) = w.running("Fix login", "first").await;
    let draft = w.create("Draft").await;
    let before = (
        w.count("task").await,
        w.count("task_revision").await,
        w.count("audit_event").await,
        w.rows("step", &run).await,
    );

    for (tail, body) in [
        ("/tasks".to_owned(), json!({"title":"x"})),
        (
            format!("/tasks/{draft}/edit"),
            json!({"expected_revision":1,"title":"x","brief":brief()}),
        ),
        (format!("/tasks/{task}/queue"), json!({"priority":1})),
        (
            format!("/tasks/{task}/start"),
            json!({"expected_task_revision":2,"source_revision":REVISION}),
        ),
        (format!("/tasks/{draft}/cancel"), json!({})),
        (format!("/runs/{run}/cancel"), json!({"reason":"stop"})),
        (format!("/runs/{run}/rerun"), json!({"node_key":"context"})),
    ] {
        let uri = w.path(&tail);
        let response = w
            .request(
                "POST",
                &uri,
                Some(OBSERVER),
                Some("observer"),
                body.to_string(),
            )
            .await;
        assert_eq!(refusal(&response), (403, "forbidden"), "{tail}");
        let response = w
            .request("POST", &uri, None, Some("anonymous"), body.to_string())
            .await;
        assert_eq!(refusal(&response), (401, "unauthenticated"), "{tail}");
    }
    let after = (
        w.count("task").await,
        w.count("task_revision").await,
        w.count("audit_event").await,
        w.rows("step", &run).await,
    );
    assert_eq!(after, before, "a refused write changes nothing");

    for tail in [
        "/tasks".to_owned(),
        "/tasks/next".to_owned(),
        format!("/tasks/{task}"),
    ] {
        let granted = w.path(&tail);
        let (status, body) = w
            .request("GET", &granted, Some(OBSERVER), None, String::new())
            .await;
        assert_eq!(status, StatusCode::OK, "{tail}: {body}");
        let hidden = format!("/api/v1/projects/{}{tail}", w.other);
        let response = w
            .request("GET", &hidden, Some(OBSERVER), None, String::new())
            .await;
        assert_eq!(refusal(&response), (404, "project_not_found"), "{tail}");
    }
}

#[tokio::test]
async fn nul_in_create_title_is_422() {
    let w = World::new().await;
    let audit = w.count("audit_event").await;
    let response = w.post("/tasks", json!({"title":"Fix\u{0}login"})).await;
    assert_eq!(refusal(&response), (422, "invalid_request"));
    assert_eq!(field_names(&response.1), ["title"]);
    assert_eq!(w.count("task").await, 0);
    assert_eq!(w.count("task_revision").await, 0);
    assert_eq!(w.count("audit_event").await, audit);
}

#[tokio::test]
async fn nul_in_edit_text_is_422() {
    let w = World::new().await;
    let task = w.create("Fix login").await;
    let before = (
        w.get(&format!("/tasks/{task}")).await.1,
        w.count("task_revision").await,
        w.count("audit_event").await,
    );

    let nul_brief = |field: &str, value: Value| {
        let mut nul = brief();
        nul[field] = value;
        nul
    };
    for (title, edited, field) in [
        ("Fix\u{0}login", brief(), "title"),
        (
            "Fix login",
            nul_brief("expected_result", json!("a\u{0}b")),
            "brief.expected_result",
        ),
        (
            "Fix login",
            nul_brief("acceptance_criteria", json!(["fine", "a\u{0}b"])),
            "brief.acceptance_criteria",
        ),
        (
            "Fix login",
            nul_brief("notes", json!("a\u{0}b")),
            "brief.notes",
        ),
    ] {
        let response = w
            .post(
                &format!("/tasks/{task}/edit"),
                json!({"expected_revision":1,"title":title,"brief":edited}),
            )
            .await;
        assert_eq!(refusal(&response), (422, "invalid_request"), "{field}");
        assert_eq!(field_names(&response.1), [field]);
    }

    let after = (
        w.get(&format!("/tasks/{task}")).await.1,
        w.count("task_revision").await,
        w.count("audit_event").await,
    );
    assert_eq!(after, before, "a refused edit changes nothing");
}

#[tokio::test]
async fn padded_title_is_trimmed() {
    let w = World::new().await;
    let stored = "SELECT t.title, r.title FROM olympus.task t JOIN olympus.task_revision r ON r.task_id=t.id AND r.revision=t.revision WHERE t.id=$1::uuid";

    let (status, body) = w.post("/tasks", json!({"title":" \t Fix login \n "})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["task"]["title"], "Fix login");
    let task = body["task"]["id"].as_str().expect("task id").to_owned();
    let titles: (String, String) = sqlx::query_as(stored)
        .bind(&task)
        .fetch_one(&w.db.admin)
        .await
        .expect("read the titles");
    assert_eq!(titles, ("Fix login".to_owned(), "Fix login".to_owned()));

    let longest = "a".repeat(200);
    let (status, body) = w
        .post(
            &format!("/tasks/{task}/edit"),
            json!({"expected_revision":1,"title":format!("  {longest}  "),"brief":brief()}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["title"], longest);
    let (_, read) = w.get(&format!("/tasks/{task}")).await;
    assert_eq!(read["task"]["title"], longest);
    let titles: (String, String) = sqlx::query_as(stored)
        .bind(&task)
        .fetch_one(&w.db.admin)
        .await
        .expect("read the titles");
    assert_eq!(titles, (longest.clone(), longest.clone()));

    let (status, body) = w
        .post("/tasks", json!({"title":format!("  {longest}  ")}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["task"]["title"], longest);
}

#[tokio::test]
async fn queueable_follows_stored_lifecycle() {
    let w = World::new().await;
    let (status, body) = w.post("/tasks", json!({"title":"Draft"})).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["task"]["queueable"], true, "draft");

    let queued = w.queued("Queued", 2).await;
    let (_, body) = w.get(&format!("/tasks/{queued}")).await;
    assert_eq!(body["task"]["queueable"], true, "queued: {body}");

    let (task, run) = w.running("Started", "first").await;
    let (_, body) = w.get(&format!("/tasks/{task}")).await;
    assert_eq!(body["task"]["queueable"], false, "running: {body}");
    let (status, body) = w
        .post(&format!("/runs/{run}/cancel"), json!({"reason":"stop"}))
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["run_status"], "cancelled", "{body}");
    let (_, body) = w.get(&format!("/tasks/{task}")).await;
    assert_eq!(body["task"]["state"], "backlog", "{body}");
    assert_eq!(body["task"]["queueable"], false, "started: {body}");
    let response = w
        .post(&format!("/tasks/{task}/queue"), json!({"priority":1}))
        .await;
    assert_eq!(refusal(&response), (409, "invalid_state"));

    let (status, body) = w.post(&format!("/tasks/{queued}/cancel"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["task"]["queueable"], false, "cancelled: {body}");

    let (_, body) = w.get("/tasks").await;
    let flags: Vec<_> = body["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .map(|task| task["queueable"].clone())
        .collect();
    assert_eq!(flags, [json!(true), json!(false), json!(false)], "{body}");
}
