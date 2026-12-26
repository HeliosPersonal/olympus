//! The REST requests that the fake answers, with the permission that each one needs.

use std::collections::BTreeMap;

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, Method, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};

use super::{
    Dispatch, Endpoint,
    keys::token,
    listing::{run_name, workflow_runs},
    state::{Fault, PullRequest, Shared},
};

/// The text of every injected failure. No error of a client may hold it.
const PROVIDER_TEXT: &str = "provider-text-that-must-not-leak";

pub(super) fn reply(status: u16, body: &Value) -> Response {
    Response::builder()
        .status(StatusCode::from_u16(status).expect("a valid status"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("a valid response")
}

pub(super) fn failure(status: u16) -> Response {
    reply(status, &json!({"message": PROVIDER_TEXT}))
}

/// Sends the status and the start of a body, then drops the connection.
pub(super) fn broken(status: u16, content_type: &'static str) -> Response {
    let stream = futures::stream::unfold(0, |step| async move {
        match step {
            0 => Some((Ok(Bytes::from_static(b"{")), 1)),
            1 => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                Some((Err(std::io::Error::other("injected")), 2))
            }
            _ => None,
        }
    });
    Response::builder()
        .status(StatusCode::from_u16(status).expect("a valid status"))
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from_stream(stream))
        .expect("a valid response")
}

/// The answer of an injected fault. A hanging request never gets one.
pub(super) async fn injected(fault: Fault) -> Response {
    match fault {
        Fault::Status(status) => {
            let mut response = failure(status);
            if (300..400).contains(&status) {
                response.headers_mut().insert(
                    header::LOCATION,
                    "/redirected".parse().expect("a header value"),
                );
            }
            response
        }
        Fault::RateLimit => {
            let mut response = failure(403);
            response.headers_mut().insert(
                "x-ratelimit-remaining",
                "0".parse().expect("a header value"),
            );
            response
        }
        Fault::Hang => {
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            failure(500)
        }
    }
}

pub(super) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn query_value(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| percent_decode(value))
}

struct Route<'a> {
    endpoint: Endpoint,
    permission: (&'static str, &'static str),
    rest: Vec<&'a str>,
}

fn route<'a>(method: &Method, parts: &[&'a str]) -> Option<Route<'a>> {
    let read = Method::GET;
    let (endpoint, permission) = match (method, parts) {
        (m, ["git", "ref", "heads", _, ..]) if *m == read => {
            (Endpoint::BranchHead, ("contents", "read"))
        }
        (m, ["pulls"]) if *m == Method::POST => (Endpoint::PrCreate, ("pull_requests", "write")),
        (m, ["pulls"]) if *m == read => (Endpoint::PrFind, ("pull_requests", "read")),
        (m, ["pulls", _]) if *m == Method::PATCH => {
            (Endpoint::PrUpdate, ("pull_requests", "write"))
        }
        (m, ["pulls", _]) if *m == read => (Endpoint::PrRead, ("pull_requests", "read")),
        (m, ["pulls", _, "reviews"]) if *m == read => {
            (Endpoint::Reviews, ("pull_requests", "read"))
        }
        (m, ["commits", _, "check-runs"]) if *m == read => {
            (Endpoint::CheckRuns, ("checks", "read"))
        }
        (m, ["actions", "workflows", _, "dispatches"]) if *m == Method::POST => {
            (Endpoint::Dispatch, ("actions", "write"))
        }
        (m, ["actions", "workflows", _, "runs"]) if *m == read => {
            (Endpoint::WorkflowRuns, ("actions", "read"))
        }
        (m, ["actions", "runs"]) if *m == read => (Endpoint::Runs, ("actions", "read")),
        _ => return None,
    };
    Some(Route {
        endpoint,
        permission,
        rest: parts.to_vec(),
    })
}

/// GitHub rejects a client without these.
fn has_client_headers(headers: &HeaderMap) -> bool {
    let is = |name: &str, value: &str| {
        headers
            .get(name)
            .and_then(|header| header.to_str().ok())
            .is_some_and(|header| header == value)
    };
    is("accept", "application/vnd.github+json")
        && is("x-github-api-version", "2022-11-28")
        && is("user-agent", "olympus")
}

pub(super) fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

pub(super) async fn handle(
    shared: &Shared,
    method: &Method,
    path: &str,
    query: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Response {
    if !has_client_headers(headers) {
        return failure(400);
    }
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    match segments.as_slice() {
        ["app", "installations", installation, "access_tokens"] if *method == Method::POST => {
            token(shared, installation, headers, body).await
        }
        ["repos", owner, name, parts @ ..] => {
            let repository = format!("{owner}/{name}");
            let Some(route) = route(method, parts) else {
                return failure(404);
            };
            let endpoint = route.endpoint;
            let recorded = body.clone();
            let fault = shared.lock().fault(endpoint);
            let response = if let Some(fault) = fault {
                if fault == Fault::Hang {
                    shared
                        .lock()
                        .record(endpoint, &repository, 0, recorded.clone());
                }
                injected(fault).await
            } else if !shared.has_repository(&repository) {
                failure(404)
            } else if let Some(status) =
                shared.refusal(bearer(headers), &repository, route.permission)
            {
                failure(status)
            } else {
                answer(shared, &repository, &route, query, &body)
            };
            let status = response.status().as_u16();
            let lost = {
                let mut inner = shared.lock();
                inner.record(endpoint, &repository, status, recorded);
                status < 300 && inner.loses(endpoint)
            };
            if lost {
                broken(status, "application/json")
            } else {
                response
            }
        }
        _ => failure(404),
    }
}

fn answer(
    shared: &Shared,
    repository: &str,
    route: &Route<'_>,
    query: &str,
    body: &Value,
) -> Response {
    let parts = &route.rest;
    let number = parts.get(1).and_then(|part| part.parse::<i32>().ok());
    shared.refresh(repository);
    match route.endpoint {
        Endpoint::BranchHead => {
            let branch = percent_decode(&parts[3..].join("/"));
            match shared.tip(repository, &branch) {
                Some(sha) => reply(
                    200,
                    &json!({"ref": format!("refs/heads/{branch}"), "object": {"sha": sha}}),
                ),
                None => failure(404),
            }
        }
        Endpoint::PrCreate => create_pull(shared, repository, body),
        Endpoint::PrFind => {
            let head = query_value(query, "head").unwrap_or_default();
            let owner = repository.split('/').next().unwrap_or_default();
            let inner = shared.lock();
            let found: Vec<Value> = inner
                .pulls
                .iter()
                .rev()
                .filter(|pull| {
                    pull.repository == repository && head == format!("{owner}:{}", pull.head)
                })
                .take(1)
                .map(|pull| shared.pull_json(pull))
                .collect();
            reply(200, &Value::Array(found))
        }
        Endpoint::PrRead | Endpoint::PrUpdate => {
            let now = shared.clock.now();
            let mut inner = shared.lock();
            let Some(pull) = inner
                .pulls
                .iter_mut()
                .find(|pull| pull.repository == repository && Some(pull.number) == number)
            else {
                return failure(404);
            };
            if route.endpoint == Endpoint::PrUpdate {
                if let Some(title) = body["title"].as_str() {
                    pull.title = title.to_owned();
                }
                if let Some(text) = body["body"].as_str() {
                    pull.body = text.to_owned();
                }
                pull.updated_at = now;
            }
            reply(200, &shared.pull_json(pull))
        }
        Endpoint::Reviews => {
            let inner = shared.lock();
            let reviews: Vec<Value> = number
                .and_then(|number| inner.reviews.get(&(repository.to_owned(), number)))
                .into_iter()
                .flatten()
                .map(|(user, state)| json!({"user": {"login": user}, "state": state}))
                .collect();
            reply(200, &Value::Array(reviews))
        }
        Endpoint::CheckRuns => {
            let inner = shared.lock();
            let sha = parts[1].to_owned();
            let runs: Vec<Value> = inner
                .check_runs
                .get(&(repository.to_owned(), sha))
                .into_iter()
                .flatten()
                .map(|(status, conclusion)| json!({"status": status, "conclusion": conclusion}))
                .collect();
            reply(200, &json!({"total_count": runs.len(), "check_runs": runs}))
        }
        Endpoint::Dispatch => dispatch(shared, repository, parts[2], body),
        Endpoint::Runs => {
            let head = query_value(query, "head_sha").unwrap_or_default();
            let inner = shared.lock();
            let runs: Vec<Value> = inner
                .dispatches
                .iter()
                .filter(|(repo, run)| repo == repository && run.head_sha == head)
                .map(|(_, run)| {
                    let concluded = inner.conclusions.get(&(repository.to_owned(), run.run_id));
                    json!({
                        "id": run.run_id,
                        "display_title": run.display_title,
                        "head_sha": run.head_sha,
                        "status": if concluded.is_some() { "completed" } else { "queued" },
                        "conclusion": concluded,
                    })
                })
                .collect();
            reply(
                200,
                &json!({"total_count": runs.len(), "workflow_runs": runs}),
            )
        }
        Endpoint::WorkflowRuns => workflow_runs(shared, repository, parts[2], query),
        Endpoint::Token | Endpoint::Push => failure(404),
    }
}

fn create_pull(shared: &Shared, repository: &str, body: &Value) -> Response {
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    let (head, base) = (text("head"), text("base"));
    let (Some(tip), Some(_)) = (shared.tip(repository, &head), shared.tip(repository, &base))
    else {
        return failure(422);
    };
    let updated_at = shared.clock.now();
    let mut inner = shared.lock();
    let open = inner
        .pulls
        .iter()
        .any(|pull| pull.repository == repository && pull.head == head && pull.merged_at.is_none());
    if open {
        return failure(422);
    }
    let existing = inner
        .pulls
        .iter()
        .filter(|pull| pull.repository == repository)
        .count();
    let number = 7 + i32::try_from(existing).expect("few pull requests");
    let pull = PullRequest {
        repository: repository.to_owned(),
        number,
        head,
        base,
        title: text("title"),
        body: text("body"),
        tip,
        merged_at: None,
        updated_at,
    };
    let json = shared.pull_json(&pull);
    inner.pulls.push(pull);
    reply(201, &json)
}

fn dispatch(shared: &Shared, repository: &str, workflow: &str, body: &Value) -> Response {
    let git_ref = body["ref"].as_str().unwrap_or_default().to_owned();
    let Some(head_sha) = shared.tip(repository, &git_ref) else {
        return failure(422);
    };
    let inputs: BTreeMap<String, String> = body["inputs"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let display_title = run_name(workflow, &inputs);
    let now = shared.clock.now();
    let mut inner = shared.lock();
    let run_id = inner.next_run_id();
    inner.run_times.insert(run_id, now);
    inner.dispatches.push((
        repository.to_owned(),
        Dispatch {
            workflow: workflow.to_owned(),
            git_ref,
            inputs,
            run_id,
            display_title,
            head_sha,
        },
    ));
    if inner.legacy_dispatch {
        Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Body::empty())
            .expect("a valid response")
    } else {
        reply(200, &json!({"workflow_run_id": run_id}))
    }
}
