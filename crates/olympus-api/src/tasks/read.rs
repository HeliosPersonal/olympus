//! Task reads: the backlog, one task and the next ready one.

use std::collections::HashMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
};
use olympus_app::{
    cost::Breakdown,
    tasks::{TaskError, TaskFilter, TaskOrder, TaskView},
};
use olympus_domain::{
    ids::{ProjectId, TaskId},
    tasks::TaskState,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    error::{invalid, response},
    request::{id, readable},
};
use crate::{app::AppState, auth::principal::Principal, error::ApiError};

const LIMIT: usize = 100;

/// A task as a read answers it: the board's view and the cost recorded for it.
#[derive(Serialize)]
struct Costed {
    #[serde(flatten)]
    task: TaskView,
    cost_usd_micros: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cost_usage: Option<Breakdown>,
}

/// Adds the costs with one read of the cost source.
async fn costed(
    state: &AppState,
    project: ProjectId,
    tasks: Vec<TaskView>,
) -> Result<Vec<Costed>, Response> {
    let ids: Vec<TaskId> = tasks.iter().map(|task| task.id).collect();
    let mut costs = state
        .cost
        .task_costs(project, &ids)
        .await
        .map_err(|failure| {
            tracing::error!(error = %failure, "cannot read task costs");
            ApiError::internal().into_response()
        })?;
    Ok(tasks
        .into_iter()
        .map(|task| {
            let (cost_usd_micros, cost_usage) = match costs.remove(&task.id) {
                Some(cost) => (cost.usd_micros, cost.usage),
                None => (None, None),
            };
            Costed {
                task,
                cost_usd_micros,
                cost_usage,
            }
        })
        .collect())
}

/// `{"task": …}` with the cost, or `{"task": null}`.
async fn one(state: &AppState, project: ProjectId, task: Option<TaskView>) -> Response {
    match costed(state, project, task.into_iter().collect()).await {
        Ok(tasks) => Json(json!({ "task": tasks.first() })).into_response(),
        Err(refusal) => refusal,
    }
}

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
        Ok(tasks) => match costed(&state, project, tasks).await {
            Ok(tasks) => Json(json!({ "tasks": tasks })).into_response(),
            Err(refusal) => refusal,
        },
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
        Ok(task) => one(&state, project, task).await,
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
        Ok(Some(task)) => one(&state, project, Some(task)).await,
        Ok(None) => response(TaskError::TaskNotFound),
        Err(error) => response(error),
    }
}
