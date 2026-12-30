//! The builder reads and publishes the workflow of a project.

use axum::{
    Extension, Json,
    body::to_bytes,
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::workflow::revisions::{PublishedWorkflow, WorkflowError};
use olympus_domain::{domain::actor::Actor, ids::ProjectId, workflow::graph::WorkflowGraph};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use super::reads::authorize;
use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

/// The workflow runs start with.
const KEY: &str = "default";
const BODY_LIMIT: usize = 262_144;

#[derive(Deserialize)]
struct Publish {
    expected_revision: i32,
    graph: WorkflowGraph,
}

/// The owner and the project of a write.
pub(super) fn owned_write(
    actor: Option<Extension<Actor>>,
    project: &str,
) -> Result<(Actor, ProjectId), Response> {
    let actor = match actor {
        Some(Extension(actor @ Actor::Owner(_))) => actor,
        Some(_) => return Err(error(StatusCode::FORBIDDEN, "forbidden")),
        None => return Err(error(StatusCode::UNAUTHORIZED, "unauthenticated")),
    };
    let project = project
        .parse()
        .map_err(|_| error(StatusCode::NOT_FOUND, "project_not_found"))?;
    Ok((actor, project))
}

pub(super) async fn body<T: DeserializeOwned>(request: Request) -> Result<T, Response> {
    let bytes = to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|_| error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"))?;
    serde_json::from_slice(&bytes).map_err(|_| {
        ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
            .message("invalid request")
            .into_response()
    })
}

fn answer(status: StatusCode, published: &PublishedWorkflow) -> Response {
    let body = json!({"revision": published.revision, "graph": published.graph});
    (status, Json(body)).into_response()
}

fn refused(failure: WorkflowError) -> Response {
    match failure {
        WorkflowError::ProjectNotFound => error(StatusCode::NOT_FOUND, "project_not_found"),
        WorkflowError::Conflict { current } => {
            ApiError::new(StatusCode::CONFLICT, "revision_conflict")
                .message("another revision was published")
                .with("current_revision", current)
                .into_response()
        }
        WorkflowError::Invalid(errors) => {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_graph")
                .message(errors.join("; "))
                .with("errors", json!(errors))
                .into_response()
        }
        WorkflowError::Adapter(_) => ApiError::internal().into_response(),
    }
}

pub async fn read(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(found) => found,
        Err(refusal) => return refusal,
    };
    match state.workflows.latest(project, KEY).await {
        Ok(Some(published)) => answer(StatusCode::OK, &published),
        Ok(None) => error(StatusCode::NOT_FOUND, "workflow_not_found"),
        Err(failure) => refused(failure),
    }
}

pub async fn publish(
    State(state): State<AppState>,
    Path(project): Path<String>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project) = match owned_write(actor, &project) {
        Ok(found) => found,
        Err(refusal) => return refusal,
    };
    let input: Publish = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let published = state
        .workflows
        .publish(project, KEY, input.expected_revision, input.graph, &actor)
        .await;
    match published {
        Ok(published) => answer(StatusCode::CREATED, &published),
        Err(failure) => refused(failure),
    }
}
