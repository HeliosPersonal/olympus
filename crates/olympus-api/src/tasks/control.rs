//! Starting a task, cancelling its run and rerunning a failed step.

use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::tasks::{RunCancel, StartTask};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, TaskId},
    workflow::{
        request_key::RequestKey,
        run_input::{Budget, RolePolicy, Route, RouteKind},
    },
};
use serde::Deserialize;
use serde_json::json;

use super::{
    error::{invalid, response},
    request::{body, id, owner},
};
use crate::{app::AppState, routes::runs::started};

#[derive(Deserialize)]
struct Start {
    expected_task_revision: i32,
    source_revision: String,
    budget: Option<Budget>,
    route: Option<Route>,
    role_policy: Option<RolePolicy>,
}

#[derive(Deserialize)]
struct Cancel {
    reason: String,
}

#[derive(Deserialize)]
struct Rerun {
    node_key: String,
}

fn default_budget() -> Budget {
    Budget {
        schema_version: 1,
        max_wall_clock_ms: 7_200_000,
        max_attempts_per_step: 3,
        max_cost_usd_micros: None,
    }
}

fn default_route() -> Route {
    Route {
        schema_version: 1,
        kind: RouteKind::ProductionOnly,
        targets: vec!["production".into()],
    }
}

fn default_role_policy() -> RolePolicy {
    RolePolicy {
        schema_version: 1,
        roles: BTreeMap::new(),
    }
}

fn run_target(
    actor: Option<Extension<Actor>>,
    project: &str,
    run: &str,
) -> Result<(Actor, ProjectId, RunId), Response> {
    Ok((
        owner(actor)?,
        id(project, "project_not_found")?,
        id(run, "run_not_found")?,
    ))
}

pub(super) async fn start(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    headers: HeaderMap,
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
    let task: TaskId = match id(&task, "task_not_found") {
        Ok(task) => task,
        Err(refusal) => return refusal,
    };
    let Some(request_key) = headers
        .get("Idempotency-Key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| RequestKey::try_from(value).ok())
    else {
        return invalid("Idempotency-Key", "missing or invalid key").into_response();
    };
    let input: Start = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let command = StartTask {
        project,
        task,
        request_key,
        expected_task_revision: input.expected_task_revision,
        source_revision: input.source_revision,
        budget: input.budget.unwrap_or_else(default_budget),
        route: input.route.unwrap_or_else(default_route),
        role_policy: input.role_policy.unwrap_or_else(default_role_policy),
        actor,
    };
    match state.tasks.start(command).await {
        Ok(result) => started(result),
        Err(error) => response(error),
    }
}

pub(super) async fn cancel_run(
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project, run) = match run_target(actor, &project, &run) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    let input: Cancel = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let cancelled = state
        .tasks
        .cancel_run(project, run, &input.reason, &actor)
        .await;
    let (outcome, run_status) = match cancelled {
        Ok(RunCancel::Requested { cancelling: true }) => ("requested", "cancelling"),
        Ok(RunCancel::Requested { cancelling: false }) => ("requested", "cancelled"),
        Ok(RunCancel::AlreadyRequested) => ("already_requested", "cancelling"),
        Err(error) => return response(error),
    };
    (
        StatusCode::ACCEPTED,
        Json(json!({"outcome":outcome,"run_status":run_status})),
    )
        .into_response()
}

pub(super) async fn rerun(
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project, run) = match run_target(actor, &project, &run) {
        Ok(target) => target,
        Err(refusal) => return refusal,
    };
    let input: Rerun = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    match state
        .tasks
        .rerun(project, run, &input.node_key, &actor)
        .await
    {
        Ok(outcome) => (StatusCode::ACCEPTED, Json(outcome)).into_response(),
        Err(error) => response(error),
    }
}
