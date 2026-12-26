//! The runs of one workflow file and the titles that they are listed with.

use std::{cmp::Reverse, collections::BTreeMap};

use axum::response::Response;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::{
    Dispatch,
    rest::{failure, reply},
    state::Shared,
};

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

/// The `run-name` of each workflow.
pub(super) fn run_name(workflow: &str, inputs: &BTreeMap<String, String>) -> String {
    let input = |name: &str| inputs.get(name).map_or("", String::as_str);
    // The `run-name` of each workflow.
    if workflow == "olympus-deploy.yml" {
        format!(
            "olympus-deploy {} {}",
            input("target"),
            input("approval_id")
        )
    } else {
        format!("olympus {}", input("olympus_operation_key"))
    }
}

/// The runs of one workflow file, newest first, one page of them.
pub(super) fn workflow_runs(
    shared: &Shared,
    repository: &str,
    workflow: &str,
    query: &str,
) -> Response {
    let branch = query_value(query, "branch");
    let since = match query_value(query, "created") {
        None => None,
        Some(created) => {
            let at = created
                .strip_prefix(">=")
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok());
            let Some(at) = at else {
                return failure(422);
            };
            Some(at.with_timezone(&Utc))
        }
    };
    let per_page = query_value(query, "per_page")
        .and_then(|size| size.parse::<usize>().ok())
        .unwrap_or(30)
        .min(100);
    let mut inner = shared.lock();
    inner.run_listings.push(percent_decode(query));
    let mut found: Vec<(Option<DateTime<Utc>>, &Dispatch)> = inner
        .dispatches
        .iter()
        .chain(&inner.added_runs)
        .filter(|(repo, run)| {
            repo == repository
                && run.workflow == workflow
                && branch.as_ref().is_none_or(|branch| run.git_ref == *branch)
        })
        .map(|(_, run)| (inner.run_times.get(&run.run_id).copied(), run))
        .filter(|(at, _)| since.is_none_or(|since| at.is_some_and(|at| at >= since)))
        .collect();
    found.sort_by_key(|(at, run)| Reverse((*at, run.run_id)));
    let total = found.len();
    let runs: Vec<Value> = found
        .into_iter()
        .take(per_page)
        .map(|(_, run)| {
            let concluded = inner.conclusions.get(&(repository.to_owned(), run.run_id));
            json!({
                "id": run.run_id,
                "display_title": run.display_title,
                "status": if concluded.is_some() { "completed" } else { "queued" },
                "conclusion": concluded,
            })
        })
        .collect();
    reply(200, &json!({"total_count": total, "workflow_runs": runs}))
}
