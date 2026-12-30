//! The timeline of a project's events, without payloads.

use std::collections::HashMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::json;

use super::reads::{authorize, existing};
use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

const MAX_LIMIT: u32 = 100;
const DEFAULT_LIMIT: u32 = 50;

pub async fn read(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(v) => v,
        Err(response) => return response,
    };
    if let Err(response) = existing(&state, project).await {
        return response;
    }
    let limit = query.get("limit").map_or(Some(DEFAULT_LIMIT), |text| {
        text.parse().ok().filter(|v| (1..=MAX_LIMIT).contains(v))
    });
    let before = query
        .get("before")
        .map(|text| DateTime::parse_from_rfc3339(text).map(|at| at.with_timezone(&Utc)))
        .transpose();
    let (Some(limit), Ok(before)) = (limit, before) else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    match state.reads.events(project, before, limit).await {
        Ok(page) => {
            // The cursor keeps the microseconds the database compares.
            let next_before = page
                .next_before
                .map(|at| at.to_rfc3339_opts(SecondsFormat::Micros, true));
            Json(json!({ "events": page.events, "next_before": next_before })).into_response()
        }
        Err(_) => ApiError::internal().into_response(),
    }
}
