//! The read route of the post-release observation of a run.

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_domain::ids::RunId;
use serde_json::json;

use super::reads::authorize;
use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

pub async fn read(
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    let Ok(run) = run.parse::<RunId>() else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    match state.observations.run_observation(project, run).await {
        Ok(Some(view)) => Json(json!({ "observation": view })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => ApiError::internal().into_response(),
    }
}
