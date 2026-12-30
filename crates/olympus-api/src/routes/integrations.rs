//! `GET /api/v1/integrations`: which integrations the settings of this process cover. The answer
//! carries names and states only; no value is kept.

use axum::{
    Extension, Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::json;

use crate::{app::AppState, auth::principal::Principal, error::error};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum IntegrationState {
    Configured,
    NotConfigured,
    Disabled,
}

#[derive(Debug, Clone, Copy, Serialize)]
struct Integration {
    name: &'static str,
    state: IntegrationState,
}

/// The states, derived once at startup.
#[derive(Debug, Clone)]
pub struct Integrations([Integration; 6]);

impl Integrations {
    /// Reads which settings are set through `lookup`, which returns `None` for unset variables.
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<String>) -> Self {
        use IntegrationState::{Configured, Disabled, NotConfigured};
        let set = |name: &str| lookup(name).is_some_and(|value| !value.trim().is_empty());
        let configured = |yes: bool| if yes { Configured } else { NotConfigured };
        let pinned =
            lookup("OLYMPUS_GITHUB_PINS").is_some_and(|value| !matches!(value.trim(), "" | "[]"));
        let telemetry = if !set("OTEL_EXPORTER_OTLP_ENDPOINT") {
            NotConfigured
        } else if lookup("OTEL_SDK_DISABLED").as_deref() == Some("true") {
            Disabled
        } else {
            Configured
        };
        let states = [
            (
                "github",
                configured(pinned || set("OLYMPUS_GITHUB_WEBHOOK_SECRET")),
            ),
            // The API process has no client for either of these.
            ("kubernetes", Disabled),
            ("infisical", Disabled),
            ("telemetry", telemetry),
            (
                "telegram",
                configured(
                    set("OLYMPUS_OWNER_CHANNEL_KEY") && set("OLYMPUS_TELEGRAM_BOT_USERNAME"),
                ),
            ),
            (
                "agents",
                configured(set("OLYMPUS_AGENT_TOKEN_KEY") && set("OLYMPUS_AGENT_API_BIND")),
            ),
        ];
        Self(states.map(|(name, state)| Integration { name, state }))
    }
}

pub async fn read(
    State(state): State<AppState>,
    principal: Option<Extension<Principal>>,
) -> Response {
    if principal.is_none() {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    }
    Json(json!({ "integrations": state.integrations.0 })).into_response()
}
