//! The decision inbox routes: parse the request, scope it to the member and redact for observers.

use std::collections::HashMap;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use olympus_app::{inbox::InboxFilter, reads::ProjectScope};
use olympus_domain::{ids::ProjectId, inbox::InboxKind};
use serde_json::json;
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::principal::{HumanPrincipal, MemberRole, Principal},
    error::{ApiError, error},
};

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 200;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/inbox", get(list))
        .route("/api/v1/inbox/{item_id}", get(read))
}

async fn list(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Some(Extension(Principal::Human(human))) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let filter = match parse_filter(&query) {
        Ok(filter) => filter,
        Err(rejected) => return invalid(&rejected),
    };
    let observer = human.role != MemberRole::Owner;
    if let Some(project) = filter.project_id
        && observer
        && !human.project_ids.contains(&project)
    {
        return error(StatusCode::NOT_FOUND, "project_not_found");
    }
    match state.inbox.list(&scope(human), &filter).await {
        Ok(mut page) => {
            if observer {
                page.items = page.items.into_iter().map(|item| item.redact()).collect();
            }
            Json(json!({ "items": page.items, "total": page.total })).into_response()
        }
        Err(_) => ApiError::internal().into_response(),
    }
}

async fn read(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
    Path(item_id): Path<String>,
) -> Response {
    let Some(Extension(Principal::Human(human))) = principal else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let not_found = || error(StatusCode::NOT_FOUND, "item_not_found");
    if !is_item_id(&item_id) {
        return not_found();
    }
    let observer = human.role != MemberRole::Owner;
    match state.inbox.get(&scope(human), &item_id).await {
        Ok(Some(item)) => {
            let item = if observer { item.redact() } else { item };
            Json(json!({ "item": item })).into_response()
        }
        Ok(None) => not_found(),
        Err(_) => ApiError::internal().into_response(),
    }
}

fn scope(human: HumanPrincipal) -> ProjectScope {
    if human.role == MemberRole::Owner {
        ProjectScope::All
    } else {
        ProjectScope::Only(human.project_ids)
    }
}

/// The first query field the filter cannot take.
#[derive(Debug, thiserror::Error)]
#[error("invalid value of {0}")]
struct InvalidField(&'static str);

fn parse_filter(query: &HashMap<String, String>) -> Result<InboxFilter, InvalidField> {
    let kinds = match query.get("kind") {
        Some(csv) => csv
            .split(',')
            .map(str::parse::<InboxKind>)
            .collect::<Result<_, _>>()
            .map_err(|_| InvalidField("kind"))?,
        None => Vec::new(),
    };
    let project_id = query
        .get("project_id")
        .map(|id| id.parse::<ProjectId>())
        .transpose()
        .map_err(|_| InvalidField("project_id"))?;
    let limit = match query.get("limit") {
        Some(limit) => limit
            .parse()
            .ok()
            .filter(|limit| (1..=MAX_LIMIT).contains(limit))
            .ok_or(InvalidField("limit"))?,
        None => DEFAULT_LIMIT,
    };
    Ok(InboxFilter {
        kinds,
        project_id,
        limit,
    })
}

fn invalid(rejected: &InvalidField) -> Response {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
        .message("invalid request")
        .with(
            "fields",
            json!([{"field":rejected.0,"reason":"invalid value"}]),
        )
        .into_response()
}

/// `step:` or `run:` followed by a UUID.
fn is_item_id(id: &str) -> bool {
    id.strip_prefix("step:")
        .or_else(|| id.strip_prefix("run:"))
        .is_some_and(|uuid| Uuid::parse_str(uuid).is_ok())
}
