use axum::{
    Extension, Json,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use olympus_app::artifacts::{ArtifactError, ListRunArtifacts, OpenArtifact};
use olympus_domain::ids::{ArtifactId, ProjectId, RunId};
use serde_json::json;

use super::{internal, percent_encode, view_json};
use crate::error::error;
use crate::{app::AppState, auth::principal::Principal};

pub async fn download(
    State(state): State<AppState>,
    Path((project, artifact)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let (Ok(project), Ok(artifact)) =
        (project.parse::<ProjectId>(), artifact.parse::<ArtifactId>())
    else {
        return error(StatusCode::NOT_FOUND, "artifact_not_found");
    };
    if !principal.can_read_project(project) {
        return error(StatusCode::NOT_FOUND, "artifact_not_found");
    }
    send_artifact(&state, project, artifact).await
}

/// The bytes of an artifact of the project, or the error for it.
pub(crate) async fn send_artifact(
    state: &AppState,
    project: ProjectId,
    artifact: ArtifactId,
) -> Response {
    match OpenArtifact::new(state.artifact_catalog.clone(), state.artifacts.clone())
        .execute(project, artifact)
        .await
    {
        Ok((view, object)) => {
            let disposition = format!(
                "attachment; filename*=UTF-8''{}",
                percent_encode(&view.name)
            );
            let mut response = Response::new(Body::from_stream(object.stream));
            let headers = response.headers_mut();
            let mut put = |name: header::HeaderName, value: String| {
                if let Ok(value) = header::HeaderValue::from_str(&value) {
                    headers.insert(name, value);
                }
            };
            put(header::CONTENT_LENGTH, object.size.to_string());
            put(header::CONTENT_TYPE, "application/octet-stream".to_owned());
            put(header::CONTENT_DISPOSITION, disposition);
            put(header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned());
            put(header::ETAG, format!("\"sha256-{}\"", view.sha256));
            put(
                header::HeaderName::from_static("x-olympus-media-type"),
                view.media_type.clone(),
            );
            response
        }
        Err(ArtifactError::NotFound) => error(StatusCode::NOT_FOUND, "artifact_not_found"),
        Err(ArtifactError::Gone) => error(StatusCode::GONE, "artifact_gone"),
        Err(err) => internal("artifact download failed", &err),
    }
}

pub async fn list(
    State(state): State<AppState>,
    Path((project, run)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let Some(Extension(principal)) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let (Ok(project), Ok(run)) = (project.parse::<ProjectId>(), run.parse::<RunId>()) else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    if !principal.can_read_project(project) {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    }
    let exists = state.run_directory.exists(project, run).await;
    match exists {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(err) => return internal("run lookup failed", &err),
    }
    match ListRunArtifacts::new(state.artifact_catalog.clone())
        .execute(project, run)
        .await
    {
        Ok(views) => {
            let artifacts: Vec<_> = views.iter().map(view_json).collect();
            Json(json!({ "artifacts": artifacts })).into_response()
        }
        Err(err) => internal("artifact list failed", &err),
    }
}
