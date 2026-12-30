//! The owner's writes to a task.

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::tasks::{TaskError, TaskView};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, TaskId},
    tasks::Brief,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    error::{invalid, response},
    request::{body, id, owner},
};
use crate::{app::AppState, error::ApiError};

#[derive(Deserialize)]
struct Create {
    title: String,
}

#[derive(Deserialize)]
struct Edit {
    expected_revision: i32,
    title: String,
    brief: Brief,
}

#[derive(Deserialize)]
struct Queue {
    priority: i16,
    before_task_id: Option<TaskId>,
}

/// The field is required: `null` clears the limit, a body without it does not.
#[derive(Deserialize)]
struct Budget {
    budget_usd_micros: Value,
}

#[derive(Deserialize)]
struct Empty {}

fn answer(status: StatusCode, result: Result<TaskView, TaskError>) -> Response {
    match result {
        Ok(task) => (status, Json(json!({ "task": task }))).into_response(),
        Err(error) => response(error),
    }
}

fn target(
    actor: Option<Extension<Actor>>,
    project: &str,
    task: &str,
) -> Result<(Actor, ProjectId, TaskId), Response> {
    Ok((
        owner(actor)?,
        id(project, "project_not_found")?,
        id(task, "task_not_found")?,
    ))
}

pub(super) async fn create(
    State(state): State<AppState>,
    Path(project): Path<String>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let actor = match owner(actor) {
        Ok(actor) => actor,
        Err(refusal) => return refusal,
    };
    let project: ProjectId = match id(&project, "project_not_found") {
        Ok(project) => project,
        Err(refusal) => return refusal,
    };
    let input: Create = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let created = state.tasks.create(project, &input.title, &actor).await;
    answer(StatusCode::CREATED, created)
}

pub(super) async fn edit(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project, task) = match target(actor, &project, &task) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    let input: Edit = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let edited = state
        .tasks
        .edit(
            project,
            task,
            input.expected_revision,
            &input.title,
            input.brief,
            &actor,
        )
        .await;
    answer(StatusCode::OK, edited)
}

pub(super) async fn queue(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project, task) = match target(actor, &project, &task) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    let input: Queue = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let queued = state
        .tasks
        .queue(project, task, input.priority, input.before_task_id, &actor)
        .await;
    answer(StatusCode::OK, queued)
}

pub(super) async fn budget(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (_, project, task) = match target(actor, &project, &task) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    let input: Budget = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let limit = match input.budget_usd_micros {
        Value::Null => None,
        value => match value.as_i64().filter(|micros| *micros > 0) {
            Some(micros) => Some(micros),
            None => return invalid("budget_usd_micros", "invalid value").into_response(),
        },
    };
    let saved = state.tasks.set_budget(project, task, limit).await;
    answer(StatusCode::OK, saved)
}

pub(super) async fn cancel(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project, task) = match target(actor, &project, &task) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    if let Err(refusal) = body::<Empty>(request).await {
        return refusal;
    }
    match state.tasks.cancel(project, task, &actor).await {
        // The task cancel route names the live run's refusal differently.
        Err(TaskError::RunActive { run_id }) => ApiError::new(StatusCode::CONFLICT, "run_active")
            .message("a run of the task is live")
            .with("run_id", json!(run_id))
            .into_response(),
        cancelled => answer(StatusCode::OK, cancelled),
    }
}
