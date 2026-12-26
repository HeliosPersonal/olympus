//! The gateway's outbox and channel state. Each route checks the owner-channel token.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_app::owner_channel::{Claimed, OutboxError, OutboxMessage};
use olympus_domain::owner_channel::{
    ChannelChange, DeliveryResult, NoticeKind, OutboxId, ProductionFacts, Reply, ReplyButton,
    render_notice, render_production,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use uuid::Uuid;

use super::update_route::authorize;
use crate::{
    app::AppState,
    auth::config::AuthConfig,
    error::{ApiError, error},
};

const MAX_DETAIL_CHARS: usize = 200;

#[derive(Deserialize)]
pub(super) struct ClaimRequest {
    limit: i64,
    lease_ms: i64,
}

fn invalid() -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Box<Response>> {
    serde_json::from_slice(body).map_err(|_| Box::new(invalid()))
}

fn failure(cause: &OutboxError) -> Response {
    match cause {
        OutboxError::NotFound => error(StatusCode::NOT_FOUND, "outbox_not_found"),
        OutboxError::InvalidArgument(_) => invalid(),
        OutboxError::Other(cause) => {
            tracing::warn!(%cause, "the outbox failed");
            ApiError::internal().into_response()
        }
    }
}

/// The message of a production decision, with the facts of the run's newest candidate.
async fn production(
    claimed: &Claimed,
    origin: &str,
    state: &AppState,
) -> (String, Vec<Vec<ReplyButton>>) {
    let notice = &claimed.notice;
    let candidate = match (notice.project_id, notice.run_id) {
        (Some(project), Some(run)) => state
            .release
            .run_candidate(project, run)
            .await
            // The message still goes out; its evidence reads as missing.
            .inspect_err(|cause| tracing::warn!(%cause, "the release candidate was not read"))
            .ok()
            .flatten(),
        _ => None,
    };
    let facts = candidate.as_ref().map(|candidate| ProductionFacts {
        target: &candidate.target,
        image_digest: &candidate.image_digest,
        source_sha: &candidate.source_sha,
        qualified: candidate.verdict.qualified,
    });
    render_production(
        notice,
        facts.as_ref(),
        claimed.node_key.as_deref(),
        origin,
        &state.redactor,
        claimed.locale,
    )
}

/// The message of a rollback decision, with the facts of the prepared proposal. `None` leaves the
/// plain notice.
async fn rollback(
    claimed: &Claimed,
    origin: &str,
    state: &AppState,
) -> Option<(String, Vec<Vec<ReplyButton>>)> {
    let notice = &claimed.notice;
    let node_key = claimed.node_key.as_deref()?;
    let view = state
        .approval
        .view(notice.project_id?, notice.run_id?, node_key)
        .await
        .inspect_err(|cause| tracing::warn!(%cause, "the rollback proposal was not read"))
        .ok()?;
    let subject = view.subject?;
    let facts = ProductionFacts {
        target: &subject.target,
        image_digest: &subject.image_digest,
        source_sha: &subject.source_sha,
        qualified: view.verdict.is_some_and(|verdict| verdict.qualified),
    };
    Some(render_production(
        notice,
        Some(&facts),
        Some(node_key),
        origin,
        &state.redactor,
        claimed.locale,
    ))
}

async fn message(claimed: Claimed, origin: &str, state: &AppState) -> OutboxMessage {
    let decision = match claimed.notice.kind {
        NoticeKind::ProductionDecision => Some(production(&claimed, origin, state).await),
        NoticeKind::RollbackDecision => rollback(&claimed, origin, state).await,
        _ => None,
    };
    let (text, mut buttons) = decision
        .unwrap_or_else(|| render_notice(&claimed.notice, origin, &state.redactor, claimed.locale));
    if claimed.edit_message_ids.is_empty() {
        let found = state.commands.notice_buttons(
            claimed.member_id,
            claimed.chat_id,
            claimed.locale,
            &claimed.notice,
        );
        match found.await {
            Ok(rows) => buttons.extend(rows),
            // The message still goes out; its link leads to the portal.
            Err(cause) => tracing::warn!(%cause, "the run buttons failed"),
        }
    }
    let chat_id = claimed.chat_id;
    let ops = if claimed.edit_message_ids.is_empty() {
        vec![Reply::Send {
            chat_id,
            text,
            buttons,
            priority: Some(claimed.priority),
        }]
    } else {
        claimed
            .edit_message_ids
            .iter()
            .map(|&message_id| Reply::Edit {
                chat_id,
                message_id,
                text: text.clone(),
                buttons: buttons.clone(),
            })
            .collect()
    };
    OutboxMessage {
        outbox_id: claimed.id,
        ops,
    }
}

pub(super) async fn claim(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let config = match authorize(&state, config, &headers) {
        Ok(config) => config,
        Err(refusal) => return *refusal,
    };
    let Some(origin) = config.public_origin.as_deref() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "owner_channel_not_configured",
        );
    };
    let request: ClaimRequest = match parse(&body) {
        Ok(request) => request,
        Err(refusal) => return *refusal,
    };
    match state.outbox.claim(request.limit, request.lease_ms).await {
        Ok(claimed) => {
            let mut messages = Vec::with_capacity(claimed.len());
            for row in claimed {
                messages.push(message(row, origin, &state).await);
            }
            Json(json!({ "messages": messages })).into_response()
        }
        Err(cause) => failure(&cause),
    }
}

pub(super) async fn result(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    Path(outbox_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(refusal) = authorize(&state, config, &headers) {
        return *refusal;
    }
    let Ok(id) = outbox_id.parse::<Uuid>() else {
        return error(StatusCode::NOT_FOUND, "outbox_not_found");
    };
    let report: DeliveryResult = match parse(&body) {
        Ok(report) => report,
        Err(refusal) => return *refusal,
    };
    if matches!(&report, DeliveryResult::Failed { error } if error.chars().count() > MAX_DETAIL_CHARS)
    {
        return invalid();
    }
    match state.outbox.report(OutboxId(id), report).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(cause) => failure(&cause),
    }
}

pub(super) async fn channel_state(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(refusal) = authorize(&state, config, &headers) {
        return *refusal;
    }
    let change: ChannelChange = match parse(&body) {
        Ok(change) => change,
        Err(refusal) => return *refusal,
    };
    let long = |detail: &String| detail.chars().count() > MAX_DETAIL_CHARS;
    if change.detail.as_ref().is_some_and(long) {
        return invalid();
    }
    match state.outbox.set_channel_state(change).await {
        Ok(changed) => Json(json!({ "changed": changed })).into_response(),
        Err(cause) => failure(&cause),
    }
}
