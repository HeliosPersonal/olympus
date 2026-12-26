//! The owner's bot settings and the resume of paused work in the portal.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::NaiveTime;
use olympus_app::owner_channel::{ControlError, PrefError};
use olympus_domain::{
    ids::{ProjectId, RunId},
    owner_channel::{Locale, Preferences, ResumeAllOutcome, ResumeOutcome},
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::binding_routes::owner;
use crate::{
    app::AppState,
    auth::principal::Principal,
    error::{ApiError, error},
};

const TIME: &str = "%H:%M";

#[derive(Deserialize)]
struct Body {
    locale: String,
    timezone: String,
    quiet_start: String,
    quiet_end: String,
    digest_time: String,
}

fn view(p: &Preferences) -> Value {
    let time = |at: NaiveTime| at.format(TIME).to_string();
    let locale = match p.locale {
        Locale::En => "en",
        Locale::Uk => "uk",
    };
    json!({
        "locale": locale,
        "timezone": p.timezone,
        "quiet_start": time(p.quiet_start),
        "quiet_end": time(p.quiet_end),
        "digest_time": time(p.digest_time),
    })
}

fn preferences(body: Body) -> Result<Preferences, PrefError> {
    let time = |field: &'static str, text: &str| {
        NaiveTime::parse_from_str(text, TIME).map_err(|_| PrefError::InvalidTime(field))
    };
    Ok(Preferences {
        locale: match body.locale.as_str() {
            "en" => Locale::En,
            "uk" => Locale::Uk,
            _ => return Err(PrefError::InvalidLocale),
        },
        quiet_start: time("quiet_start", &body.quiet_start)?,
        quiet_end: time("quiet_end", &body.quiet_end)?,
        digest_time: time("digest_time", &body.digest_time)?,
        timezone: body.timezone,
    })
}

fn refused(failure: &PrefError) -> Response {
    let field = match failure {
        PrefError::InvalidLocale => "locale",
        PrefError::InvalidTimezone => "timezone",
        PrefError::InvalidTime(field) => field,
        PrefError::Other(cause) => {
            tracing::warn!(%cause, "the preferences failed");
            return ApiError::internal().into_response();
        }
    };
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
        .message("invalid request")
        .with("fields", json!([{"field":field,"reason":"invalid value"}]))
        .into_response()
}

fn failure(cause: &ControlError) -> Response {
    if matches!(cause, ControlError::RunNotFound) {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    }
    tracing::warn!(%cause, "the owner control failed");
    ApiError::internal().into_response()
}

pub(super) async fn read_preferences(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    match state.preferences.get(human.member_id).await {
        Ok(found) => Json(view(&found)).into_response(),
        Err(cause) => refused(&cause),
    }
}

pub(super) async fn save_preferences(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    body: Bytes,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    let Ok(body) = serde_json::from_slice(&body) else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    };
    let new = match preferences(body) {
        Ok(new) => new,
        Err(cause) => return refused(&cause),
    };
    match state.preferences.save(human.member_id, &new).await {
        Ok(()) => Json(view(&new)).into_response(),
        Err(cause) => refused(&cause),
    }
}

pub(super) async fn pause(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    if let Err(rejected) = owner(principal) {
        return rejected.into_response();
    }
    let control = &state.owner_control;
    let found = control.store.active_pause().await;
    let cap = control.capacity.agent_cap().await;
    match (found, cap) {
        (Ok(found), Ok(cap)) => Json(json!({
            "paused": found.is_some(),
            "paused_at": found.map(|pause| pause.paused_at),
            "cap": cap.max_active,
        }))
        .into_response(),
        _ => ApiError::internal().into_response(),
    }
}

pub(super) async fn resume_all(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    let actor = Principal::Human(human).actor();
    match state.owner_control.resume_all(&actor).await {
        Ok(ResumeAllOutcome::Resumed { restored }) => {
            Json(json!({"outcome":"resumed","cap":restored})).into_response()
        }
        Ok(ResumeAllOutcome::NotPausedByBot { cap }) => {
            Json(json!({"outcome":"not_paused","cap":cap})).into_response()
        }
        Err(cause) => failure(&cause),
    }
}

pub(super) async fn resume_run(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    Path((project, run)): Path<(String, String)>,
) -> Response {
    let human = match owner(principal) {
        Ok(human) => human,
        Err(rejected) => return rejected.into_response(),
    };
    let (Ok(project), Ok(run)) = (project.parse::<Uuid>(), run.parse::<Uuid>()) else {
        return error(StatusCode::NOT_FOUND, "run_not_found");
    };
    let (project, run) = (ProjectId::from_uuid(project), RunId::from_uuid(run));
    let actor = Principal::Human(human).actor();
    let control = &state.owner_control;
    let resumed = control
        .runs
        .resume_run(&actor, Some(project), run, "portal")
        .await;
    let (outcome, reason) = match resumed {
        Ok(ResumeOutcome::Resumed { .. }) => ("resumed", None),
        Ok(ResumeOutcome::HeldAgain(reason)) => ("held_again", Some(reason)),
        Ok(ResumeOutcome::NotPaused(_)) => {
            return error(StatusCode::CONFLICT, "run_not_paused");
        }
        Err(cause) => return failure(&cause),
    };
    match control.store.run_line(run).await {
        Ok(Some(line)) => Json(json!({
            "outcome": outcome,
            "run_status": line.status,
            "reason": reason,
        }))
        .into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "run_not_found"),
        Err(cause) => failure(&cause),
    }
}
