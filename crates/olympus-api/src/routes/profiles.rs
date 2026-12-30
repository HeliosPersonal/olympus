//! The Agents screen reads and publishes role profiles.

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_app::profiles::{EditError, ProfileEdit};
use olympus_domain::{
    agent_contract::Effort, domain::actor::Actor, profiles::ProfileRevision, workflow::roles::Role,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    reads::authorize,
    workflow::{body, owned_write},
};
use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

const ROLES: [Role; 5] = [
    Role::Explorer,
    Role::Analyst,
    Role::Developer,
    Role::Qa,
    Role::Oracle,
];

#[derive(Deserialize)]
struct Publish {
    expected_revision: i32,
    model: String,
    effort: Option<Effort>,
    instructions: String,
}

fn view(revision: &ProfileRevision) -> Value {
    let profile = &revision.profile;
    json!({
        "profile_key": profile.profile_key,
        "revision": revision.revision,
        "client": profile.client,
        "model": profile.model,
        "effort": profile.effort,
        "instructions": profile.instructions,
        "tools": profile.tools,
        "budget": profile.budget,
    })
}

fn refused(failure: EditError) -> Response {
    match failure {
        EditError::ProjectNotFound => error(StatusCode::NOT_FOUND, "project_not_found"),
        EditError::Missing => ApiError::new(StatusCode::CONFLICT, "profile_missing")
            .message("the role has no published profile")
            .into_response(),
        EditError::Conflict { current } => ApiError::new(StatusCode::CONFLICT, "revision_conflict")
            .message("another revision was published")
            .with("current_revision", current)
            .into_response(),
        EditError::Invalid(problems) => {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_profile")
                .message(format!("invalid profile: {problems:?}"))
                .into_response()
        }
        EditError::Adapter(_) => ApiError::internal().into_response(),
    }
}

pub async fn list(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let (_, project) = match authorize(principal, project.parse().ok(), "project_not_found") {
        Ok(found) => found,
        Err(refusal) => return refusal,
    };
    match state.profiles.latest_by_role(project, &ROLES).await {
        Ok(latest) => {
            let roles: Vec<Value> = ROLES
                .iter()
                .zip(latest)
                .map(|(role, profile)| json!({"role": role, "profile": profile.as_ref().map(view)}))
                .collect();
            Json(json!({ "roles": roles })).into_response()
        }
        Err(failure) => refused(failure),
    }
}

pub async fn publish(
    State(state): State<AppState>,
    Path((project, role)): Path<(String, String)>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (actor, project) = match owned_write(actor, &project) {
        Ok(found) => found,
        Err(refusal) => return refusal,
    };
    let Ok(role) = role.parse::<Role>() else {
        return error(StatusCode::NOT_FOUND, "role_not_found");
    };
    let input: Publish = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let edit = ProfileEdit {
        model: input.model,
        effort: input.effort,
        instructions: input.instructions,
    };
    let published = state
        .profiles
        .republish(&actor, project, role, input.expected_revision, edit)
        .await;
    match published {
        Ok(published) => (
            StatusCode::CREATED,
            Json(json!({"role": role, "profile": view(&published)})),
        )
            .into_response(),
        Err(failure) => refused(failure),
    }
}
