//! Who may call a task route, and what its path and body hold.

use std::str::FromStr;

use axum::{
    Extension,
    body::to_bytes,
    extract::Request,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use olympus_domain::{domain::actor::Actor, ids::ProjectId};
use serde::de::DeserializeOwned;

use super::error::invalid;
use crate::{auth::principal::Principal, error::error};

const BODY_LIMIT: usize = 262_144;

/// An id from the path. A malformed one gives the same answer as an unknown one.
pub(super) fn id<T: FromStr>(text: &str, not_found: &'static str) -> Result<T, Response> {
    text.parse()
        .map_err(|_| error(StatusCode::NOT_FOUND, not_found))
}

/// Writes are for the owner.
pub(super) fn owner(actor: Option<Extension<Actor>>) -> Result<Actor, Response> {
    match actor {
        None => Err(error(StatusCode::UNAUTHORIZED, "unauthenticated")),
        Some(Extension(actor @ Actor::Owner(_))) => Ok(actor),
        Some(_) => Err(error(StatusCode::FORBIDDEN, "forbidden")),
    }
}

/// The project of a read the caller may make.
pub(super) fn readable(
    principal: Option<Extension<Principal>>,
    project: &str,
) -> Result<ProjectId, Response> {
    let Some(Extension(principal)) = principal else {
        return Err(error(StatusCode::UNAUTHORIZED, "unauthenticated"));
    };
    let project = id(project, "project_not_found")?;
    if !principal.can_read_project(project) {
        return Err(error(StatusCode::NOT_FOUND, "project_not_found"));
    }
    Ok(project)
}

pub(super) async fn body<T: DeserializeOwned>(request: Request) -> Result<T, Response> {
    let bytes = to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|_| error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"))?;
    serde_json::from_slice(&bytes).map_err(|_| invalid("body", "invalid JSON body").into_response())
}
