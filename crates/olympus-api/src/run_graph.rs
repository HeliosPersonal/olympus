//! `GET /api/v1/projects/{project_id}/runs/{run_id}/graph`: a run on its workflow graph.

use axum::{
    Extension,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use olympus_domain::ids::{ProjectId, RunId};
use sha2::{Digest, Sha256};

use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

pub(crate) async fn read(
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
    headers: HeaderMap,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let Some(project) = project
        .parse::<ProjectId>()
        .ok()
        .filter(|project| principal.can_read_project(*project))
    else {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    };
    let Ok(run) = run.parse::<RunId>() else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    let found =
        olympus_app::run_graph::run_graph(state.reads.as_ref(), state.cost.as_ref(), project, run)
            .await;
    let view = match found {
        Ok(Some(view)) => view,
        Ok(None) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(failure) => {
            tracing::error!(error = %failure, "cannot read the run graph");
            return ApiError::internal().into_response();
        }
    };
    let body = match serde_json::to_vec(&view) {
        Ok(body) => body,
        Err(failure) => {
            tracing::error!(error = %failure, "cannot encode the run graph");
            return ApiError::internal().into_response();
        }
    };
    // The tag covers the whole body: cost changes without run history.
    let etag = format!("W/\"graph-{}\"", hex::encode(Sha256::digest(&body)));
    let cached = headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|value| value.as_bytes() == etag.as_bytes());
    if cached {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (header::ETAG, etag),
        ],
        body,
    )
        .into_response()
}
