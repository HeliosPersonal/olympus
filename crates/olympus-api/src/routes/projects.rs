//! The owner adds a project.

use axum::{
    Extension, Json,
    body::to_bytes,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::projects::ProjectError;
use olympus_domain::{
    domain::actor::Actor,
    project::{is_valid_project_name, is_valid_slug},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    app::AppState,
    error::{ApiError, error},
};

const BODY_LIMIT: usize = 16_384;

/// A missing value is reported like an empty one, on its own field.
#[derive(Deserialize)]
struct Create {
    #[serde(default)]
    slug: String,
    #[serde(default)]
    name: String,
}

fn invalid(fields: &[Value]) -> Response {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
        .message("invalid request")
        .with("fields", json!(fields))
        .into_response()
}

fn field(name: &str, reason: &str) -> Value {
    json!({"field":name,"reason":reason})
}

pub async fn create(
    State(state): State<AppState>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let actor = match actor {
        Some(Extension(actor @ Actor::Owner(_))) => actor,
        Some(_) => return error(StatusCode::FORBIDDEN, "forbidden"),
        None => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let Ok(bytes) = to_bytes(request.into_body(), BODY_LIMIT).await else {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large");
    };
    let Ok(input) = serde_json::from_slice::<Create>(&bytes) else {
        return invalid(&[field("body", "invalid JSON body")]);
    };
    // Every refused field is named at once; the registry reports only the first.
    let mut refused = Vec::new();
    if !is_valid_slug(&input.slug) {
        refused.push(field(
            "slug",
            "must be 1 to 63 lowercase letters, digits or hyphens, not starting with a hyphen",
        ));
    }
    if !is_valid_project_name(&input.name) {
        refused.push(field("name", "must be 1 to 200 characters"));
    }
    if !refused.is_empty() {
        return invalid(&refused);
    }
    match state
        .projects
        .register(&input.slug, &input.name, &actor)
        .await
    {
        Ok((id, true)) => (
            StatusCode::CREATED,
            Json(json!({"project":{"id":id,"slug":input.slug,"name":input.name}})),
        )
            .into_response(),
        Ok((_, false)) => ApiError::new(StatusCode::CONFLICT, "project_exists")
            .message("a project with this slug exists")
            .into_response(),
        // Both are refused above.
        Err(ProjectError::InvalidSlug) => invalid(&[field("slug", "invalid value")]),
        Err(ProjectError::InvalidName) => invalid(&[field("name", "invalid value")]),
        Err(ProjectError::Other(_)) => ApiError::internal().into_response(),
    }
}
