//! Free-text intake: submission, its thread, retries, proposals and mentions.
//!
//! Every route is for the signed-in owner; the store is not called for anyone else.

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::tasks::{OwnerScope, ProposalAction, TaskError, TaskScope};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId},
    owner_channel::Locale,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::{
    error::{invalid, response},
    request::{body, id, owner, readable},
};
use crate::{app::AppState, auth::principal::Principal, error::ApiError, error::error};

#[derive(Deserialize)]
struct Text {
    text: String,
}

#[derive(Deserialize)]
struct Retry {
    expected_attempt: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Apply,
    Dismiss,
}

#[derive(Deserialize)]
struct Resolve {
    action: Action,
    expected_revision: i32,
}

/// The project and the owner acting on it. A project the caller cannot read is unknown.
fn member(
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
    project: &str,
) -> Result<(ProjectId, MemberId), Response> {
    let project = readable(principal, project)?;
    match owner(actor)? {
        Actor::Owner(member) => Ok((project, member)),
        _ => Err(error(StatusCode::FORBIDDEN, "forbidden")),
    }
}

fn scope((project, member): (ProjectId, MemberId), task: &str) -> Result<OwnerScope, Response> {
    Ok(OwnerScope {
        scope: TaskScope {
            project,
            task: id(task, "task_not_found")?,
        },
        member,
    })
}

fn request_key(headers: &HeaderMap) -> Result<Uuid, Response> {
    headers
        .get("Idempotency-Key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| invalid("Idempotency-Key", "missing or invalid key").into_response())
}

fn answer<T: Serialize>(status: StatusCode, result: Result<T, TaskError>) -> Response {
    match result {
        Ok(view) => (status, Json(view)).into_response(),
        Err(error) => response(error),
    }
}

/// The language of the owner's preferences; they hold the default until saved.
async fn locale(state: &AppState, member: MemberId) -> Result<String, Response> {
    let preferences = state.preferences.get(member).await.map_err(|failure| {
        tracing::error!(error = %failure, "cannot read the owner preferences");
        ApiError::internal().into_response()
    })?;
    Ok(match preferences.locale {
        Locale::En => "en",
        Locale::Uk => "uk",
    }
    .to_owned())
}

pub(super) async fn submit(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let (project, member) = match member(principal, actor, &project) {
        Ok(member) => member,
        Err(refusal) => return refusal,
    };
    let key = match request_key(request.headers()) {
        Ok(key) => key,
        Err(refusal) => return refusal,
    };
    let input: Text = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let locale = match locale(&state, member).await {
        Ok(locale) => locale,
        Err(refusal) => return refusal,
    };
    let submitted = state
        .intake
        .submit(project, member, key, input.text, locale)
        .await;
    answer(StatusCode::CREATED, submitted)
}

pub(super) async fn read(
    State(state): State<AppState>,
    Path((project, task)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
) -> Response {
    let owner = match member(principal, actor, &project).and_then(|who| scope(who, &task)) {
        Ok(owner) => owner,
        Err(refusal) => return refusal,
    };
    answer(StatusCode::OK, state.intake.read(owner).await)
}

pub(super) async fn reply(
    State(state): State<AppState>,
    Path((project, task, thread)): Path<(String, String, String)>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let owner = match member(principal, actor, &project).and_then(|who| scope(who, &task)) {
        Ok(owner) => owner,
        Err(refusal) => return refusal,
    };
    let thread: Uuid = match id(&thread, "task_not_found") {
        Ok(thread) => thread,
        Err(refusal) => return refusal,
    };
    let key = match request_key(request.headers()) {
        Ok(key) => key,
        Err(refusal) => return refusal,
    };
    let input: Text = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let replied = state.intake.reply(owner, thread, key, input.text).await;
    answer(StatusCode::ACCEPTED, replied)
}

pub(super) async fn retry(
    State(state): State<AppState>,
    Path((project, task, job)): Path<(String, String, String)>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let owner = match member(principal, actor, &project).and_then(|who| scope(who, &task)) {
        Ok(owner) => owner,
        Err(refusal) => return refusal,
    };
    let job: Uuid = match id(&job, "task_not_found") {
        Ok(job) => job,
        Err(refusal) => return refusal,
    };
    let input: Retry = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let retried = state.intake.retry(owner, job, input.expected_attempt).await;
    answer(StatusCode::ACCEPTED, retried)
}

pub(super) async fn resolve(
    State(state): State<AppState>,
    Path((project, task, proposal)): Path<(String, String, String)>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
    request: Request,
) -> Response {
    let owner = match member(principal, actor, &project).and_then(|who| scope(who, &task)) {
        Ok(owner) => owner,
        Err(refusal) => return refusal,
    };
    let proposal: Uuid = match id(&proposal, "task_not_found") {
        Ok(proposal) => proposal,
        Err(refusal) => return refusal,
    };
    let input: Resolve = match body(request).await {
        Ok(input) => input,
        Err(refusal) => return refusal,
    };
    let action = match input.action {
        Action::Apply => ProposalAction::Apply,
        Action::Dismiss => ProposalAction::Dismiss,
    };
    let resolved = state
        .intake
        .resolve_proposal(owner, proposal, action, input.expected_revision)
        .await;
    answer(StatusCode::OK, resolved)
}

pub(super) async fn mentions(
    State(state): State<AppState>,
    Path(project): Path<String>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
) -> Response {
    let (project, member) = match member(principal, actor, &project) {
        Ok(member) => member,
        Err(refusal) => return refusal,
    };
    match state.intake.unread_mentions(project, member).await {
        Ok(items) => Json(json!({ "items": items })).into_response(),
        Err(error) => response(error),
    }
}

pub(super) async fn read_mention(
    State(state): State<AppState>,
    Path((project, mention)): Path<(String, String)>,
    principal: Option<Extension<Principal>>,
    actor: Option<Extension<Actor>>,
) -> Response {
    let (project, member) = match member(principal, actor, &project) {
        Ok(member) => member,
        Err(refusal) => return refusal,
    };
    let mention: Uuid = match id(&mention, "task_not_found") {
        Ok(mention) => mention,
        Err(refusal) => return refusal,
    };
    match state.intake.read_mention(project, member, mention).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => response(error),
    }
}
