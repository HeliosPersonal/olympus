use crate::{
    app::AppState,
    auth::{config::AuthConfig, principal::MemberRole},
    error::error,
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::{
    identity::SessionMember,
    members::{MemberError, NewObserver},
};
use olympus_domain::ids::{MemberId, ProjectId};
use serde::Deserialize;
use subtle::ConstantTimeEq;

/// The active member of the session cookie and the session's CSRF token.
async fn signed_in(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(SessionMember, String), Response> {
    use sha2::{Digest, Sha256};
    let value = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(';')
                .filter_map(|s| s.trim().split_once('='))
                .find(|(k, _)| *k == "olympus_session")
                .map(|(_, v)| v)
        })
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "unauthenticated"))?;
    let hash = Sha256::digest(value.as_bytes()).to_vec();
    let session = state
        .identity
        .session(&hash, state.clock.now())
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"))?;
    session
        .and_then(|s| {
            let member = s.member.filter(|m| m.active)?;
            Some((member, s.csrf_token))
        })
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "unauthenticated"))
}

/// The owner, for a write: the session, the CSRF token and the origin must all hold.
async fn owner(
    state: &AppState,
    config: Option<&AuthConfig>,
    headers: &HeaderMap,
) -> Result<MemberId, Response> {
    let (member, csrf) = signed_in(state, headers).await?;
    let origin_ok = config
        .and_then(|c| c.public_origin.as_deref())
        .is_some_and(|origin| Some(origin) == headers.get("origin").and_then(|v| v.to_str().ok()));
    let csrf_ok = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| bool::from(csrf.as_bytes().ct_eq(v.as_bytes())));
    if !origin_ok || !csrf_ok {
        return Err(error(StatusCode::FORBIDDEN, "csrf_failed"));
    }
    if member.role != MemberRole::Owner {
        return Err(error(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(member.id)
}
fn member_error(failure: MemberError) -> Response {
    match failure {
        MemberError::InvalidProject => error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_project"),
        MemberError::NotFound => error(StatusCode::NOT_FOUND, "member_not_found"),
        MemberError::OwnerImmutable => error(StatusCode::CONFLICT, "owner_is_immutable"),
        MemberError::Revoked => error(StatusCode::CONFLICT, "member_revoked"),
        MemberError::Exists => error(StatusCode::CONFLICT, "member_exists"),
        MemberError::Other(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (member, _) = match signed_in(&state, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if member.role != MemberRole::Owner {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    match state.members.list().await {
        Ok(members) => Json(serde_json::json!({ "members": members })).into_response(),
        Err(failure) => member_error(failure),
    }
}
#[derive(Deserialize)]
pub struct CreateMember {
    issuer: String,
    subject: String,
    display_name: String,
    role: String,
    project_ids: Vec<ProjectId>,
}
pub async fn create(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    Json(body): Json<CreateMember>,
) -> Response {
    let actor = match owner(&state, config.as_deref(), &headers).await {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    if body.role != "observer"
        || body.issuer.is_empty()
        || body.subject.is_empty()
        || body.display_name.is_empty()
        || body.display_name.chars().count() > 100
    {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    }
    let observer = NewObserver {
        issuer: body.issuer,
        subject: body.subject,
        display_name: body.display_name.clone(),
        project_ids: body.project_ids,
    };
    let id = match state
        .members
        .create_observer(actor, observer, state.clock.now())
        .await
    {
        Ok(id) => id,
        Err(failure) => return member_error(failure),
    };
    (StatusCode::CREATED,Json(serde_json::json!({"member":{"id":id.to_string(),"display_name":body.display_name,"role":"observer","status":"active"}}))).into_response()
}
pub async fn revoke(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    Path(id): Path<MemberId>,
) -> Response {
    let actor = match owner(&state, config.as_deref(), &headers).await {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    if actor == id {
        return error(StatusCode::CONFLICT, "owner_is_immutable");
    }
    match state.members.revoke(actor, id, state.clock.now()).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => member_error(failure),
    }
}

#[derive(Deserialize)]
pub struct RoleChange {
    role: String,
    project_ids: Vec<ProjectId>,
}
pub async fn change_role(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    Path(id): Path<MemberId>,
    Json(body): Json<RoleChange>,
) -> Response {
    let actor = match owner(&state, config.as_deref(), &headers).await {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    if actor == id {
        return error(StatusCode::CONFLICT, "owner_is_immutable");
    }
    if body.role != "observer" {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    }
    match state
        .members
        .set_observer_projects(actor, id, body.project_ids, state.clock.now())
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(failure) => member_error(failure),
    }
}
