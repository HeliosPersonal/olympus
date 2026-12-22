//! Task reads: the backlog, one task and the next ready one.

use std::collections::HashMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
};
use olympus_app::tasks::{TaskError, TaskFilter, TaskOrder};
use olympus_domain::{ids::TaskId, tasks::TaskState};
use serde_json::{Value, json};

use super::{
    error::{invalid, response},
    request::{id, readable},
};
use crate::{app::AppState, auth::principal::Principal};

const LIMIT: usize = 100;

fn refused(field: &str) -> Response {
    invalid(field, "invalid value").into_response()
}

/// The length of `q` is checked by the board.
fn filter(mut query: HashMap<String, String>) -> Result<TaskFilter, Response> {
    let state = query
        .remove("state")
        .map(|text| serde_json::from_value::<TaskState>(Value::String(text)))
        .transpose()
        .map_err(|_| refused("state"))?;
    let order = match query.remove("order").as_deref() {
        None | Some("key") => TaskOrder::Key,
        Some("backlog") => TaskOrder::Backlog,
        Some(_) => return Err(refused("order")),
    };
    let limit = match query.remove("limit") {
        None => LIMIT,
        Some(text) => text
            .parse()
            .ok()
            .filter(|limit| (1..=LIMIT).contains(limit))
            .ok_or_else(|| refused("limit"))?,
    };
    Ok(TaskFilter {
        state,
        q: query.remove("q").filter(|q| !q.is_empty()),
        limit,
        order,
    })
}

pub(super) async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let project = match readable(principal, &project) {
        Ok(project) => project,
        Err(refusal) => return refusal,
    };
    let filter = match filter(query) {
        Ok(filter) => filter,
        Err(refusal) => return refusal,
    };
    match state.tasks.list(project, &filter).await {
        Ok(tasks) => Json(json!({ "tasks": tasks })).into_response(),
        Err(error) => response(error),
    }
}

pub(super) async fn next(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let project = match readable(principal, &project) {
        Ok(project) => project,
        Err(refusal) => return refusal,
    };
    match state.tasks.next_ready(project).await {
        Ok(task) => Json(json!({ "task": task })).into_response(),
        Err(error) => response(error),
    }
}

pub(super) async fn get(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let project = match readable(principal, &project) {
        Ok(project) => project,
        Err(refusal) => return refusal,
    };
    let task: TaskId = match id(&task, "task_not_found") {
        Ok(task) => task,
        Err(refusal) => return refusal,
    };
    match state.tasks.get(project, task).await {
        Ok(Some(task)) => Json(json!({ "task": task })).into_response(),
        Ok(None) => response(TaskError::TaskNotFound),
        Err(error) => response(error),
    }
}
