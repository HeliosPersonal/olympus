//! The redacted read routes of release candidates.

use std::collections::HashMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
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

const MAX_LIMIT: u32 = 100;

pub async fn run_evidence(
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
    match state.run_directory.exists(project, run).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(_) => return ApiError::internal().into_response(),
    }
    match state.release.run_candidate(project, run).await {
        Ok(candidate) => Json(json!({ "candidate": candidate })).into_response(),
        Err(_) => ApiError::internal().into_response(),
    }
}

pub async fn candidates(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    let limit = query.get("limit").map_or(Some(MAX_LIMIT), |text| {
        text.parse().ok().filter(|v| (1..=MAX_LIMIT).contains(v))
    });
    let Some(limit) = limit else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    let target = query.get("target").map(String::as_str);
    match state.release.candidates(project, target, limit).await {
        Ok(candidates) => Json(json!({ "candidates": candidates })).into_response(),
        Err(_) => ApiError::internal().into_response(),
    }
}
