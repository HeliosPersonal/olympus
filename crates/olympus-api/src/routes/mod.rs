use axum::Router;
use axum::routing::get;

use crate::app::AppState;

mod auth;
pub mod decisions;
mod events;
mod health;
mod incidents;
pub mod integrations;
pub(crate) mod machine;
mod members;
mod portal;
mod profiles;
mod projects;
mod reads;
mod release;
mod release_approval;
mod release_evidence;
mod release_guard;
mod release_observation;
mod release_rollback;
mod release_targets;
pub(crate) mod runs;
mod usage;
mod workflow;

/// Authentication boundary applied to each API route.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RouteClass {
    Human,
    Machine,
    HumanOrAgentToken,
}

pub fn route_class(path: &str) -> RouteClass {
    match path {
        "/api/v1/projects/{project_id}/artifacts" => RouteClass::HumanOrAgentToken,
        "/api/v1/webhooks/github"
        | "/api/v1/machine/ci-results"
        | "/api/v1/machine/release-evidence"
        | "/api/v1/machine/release/claim"
        | "/api/v1/machine/release/report"
        | "/api/v1/agent/attempts/{attempt_id}/heartbeat"
        | "/api/v1/agent/attempts/{attempt_id}/inputs/{artifact_id}"
        | crate::owner_channel::UPDATES_PATH
        | crate::owner_channel::CLAIM_PATH
        | crate::owner_channel::RESULT_PATH
        | crate::owner_channel::CHANNEL_STATE_PATH => RouteClass::Machine,
        "/healthz"
        | "/readyz"
        | "/api/v1/auth/session"
        | "/api/v1/auth/login"
        | "/api/v1/auth/callback"
        | "/api/v1/auth/logout"
        | "/api/v1/auth/claim-owner"
        | "/api/v1/members"
        | "/api/v1/members/{member_id}/revoke"
        | "/api/v1/members/{member_id}/role"
        | "/api/v1/inbox"
        | "/api/v1/integrations"
        | "/api/v1/inbox/{item_id}"
        | "/api/v1/owner-channel/binding"
        | "/api/v1/owner-channel/binding/code"
        | "/api/v1/owner-channel/binding/{binding_id}/confirm"
        | "/api/v1/owner-channel/binding/{binding_id}/revoke"
        | "/api/v1/owner-channel/preferences"
        | "/api/v1/owner-channel/pause"
        | "/api/v1/owner-channel/resume"
        | "/api/v1/projects/{project_id}/runs/{run_id}/resume"
        | "/api/v1/projects/{project_id}/runs/{run_id}/provenance"
        | "/api/v1/projects"
        | "/api/v1/projects/{project_id}/workflow"
        | "/api/v1/projects/{project_id}/profiles"
        | "/api/v1/projects/{project_id}/profiles/{role}"
        | "/api/v1/projects/{project_id}/tasks"
        | "/api/v1/projects/{project_id}/usage"
        | "/api/v1/projects/{project_id}/events"
        | "/api/v1/projects/{project_id}/incidents"
        | "/api/v1/projects/{project_id}/source-revision"
        | "/api/v1/projects/{project_id}/tasks/next"
        | "/api/v1/projects/{project_id}/tasks/{task_id}"
        | "/api/v1/projects/{project_id}/tasks/{task_id}/edit"
        | "/api/v1/projects/{project_id}/tasks/{task_id}/queue"
        | "/api/v1/projects/{project_id}/tasks/{task_id}/start"
        | "/api/v1/projects/{project_id}/tasks/{task_id}/cancel"
        | "/api/v1/projects/{project_id}/runs/{run_id}/cancel"
        | "/api/v1/projects/{project_id}/runs/{run_id}/rerun"
        | "/api/v1/projects/{project_id}/runs/{run_id}/attempts"
        | "/api/v1/projects/{project_id}/runs/{run_id}/delivery"
        | "/api/v1/projects/{project_id}/runs/{run_id}/evidence"
        | "/api/v1/projects/{project_id}/release-candidates"
        | "/api/v1/projects/{project_id}/release-targets"
        | "/api/v1/projects/{project_id}/runs/{run_id}/observation"
        | "/api/v1/projects/{project_id}/runs/{run_id}/rollback"
        | "/api/v1/projects/{project_id}/release-targets/{target}/rollback-statements"
        | "/api/v1/projects/{project_id}/runs"
        | "/api/v1/projects/{project_id}/runs/{run_id}"
        | "/api/v1/projects/{project_id}/runs/{run_id}/graph"
        | "/api/v1/projects/{project_id}/artifacts/{artifact_id}"
        | "/api/v1/projects/{project_id}/runs/{run_id}/artifacts"
        | "/api/v1/projects/{project_id}/runs/{run_id}/approval/{node_key}"
        | "/api/v1/projects/{project_id}/runs/{run_id}/approval/{node_key}/revoke"
        | "/api/v1/projects/{project_id}/runs/{run_id}/steps/{node_key}/decision" => {
            RouteClass::Human
        }
        // Unknown routes fail closed under the human boundary.
        _ => RouteClass::Human,
    }
}

pub fn request_class(request: &axum::extract::Request) -> RouteClass {
    let path = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(axum::extract::MatchedPath::as_str)
        .unwrap_or(request.uri().path());
    let class = route_class(path);
    if class == RouteClass::HumanOrAgentToken {
        let bearer = request
            .headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("Bearer v1."));
        if bearer {
            return RouteClass::Machine;
        }
        return RouteClass::Human;
    }
    class
}

pub(crate) fn agent_router() -> Router<AppState> {
    Router::new()
        .merge(crate::agent::router())
        .merge(crate::artifacts::upload_router())
        .route(
            "/api/v1/agent/attempts/{attempt_id}/heartbeat",
            axum::routing::post(machine::heartbeat),
        )
        .route("/healthz", get(health::healthz))
}

/// Routes owned by this crate. Every path must stay under `/healthz`, `/readyz` or `/api/v1/`.
pub fn router() -> Router<AppState> {
    Router::new()
        .fallback(portal::serve)
        .merge(crate::agent::router())
        .merge(crate::artifacts::router())
        .merge(crate::inbox::router())
        .merge(crate::owner_channel::router())
        .merge(crate::tasks::router())
        .route("/api/v1/auth/session", get(auth::session))
        .route("/api/v1/auth/login", get(auth::login))
        .route("/api/v1/auth/callback", get(auth::callback))
        .route("/api/v1/auth/logout", axum::routing::post(auth::logout))
        .route(
            "/api/v1/auth/claim-owner",
            axum::routing::post(auth::claim_owner),
        )
        .route("/api/v1/integrations", get(integrations::read))
        .route("/api/v1/members", get(members::list).post(members::create))
        .route(
            "/api/v1/members/{member_id}/revoke",
            axum::routing::post(members::revoke),
        )
        .route(
            "/api/v1/members/{member_id}/role",
            axum::routing::post(members::change_role),
        )
        .route(
            "/api/v1/projects",
            get(reads::projects).post(projects::create),
        )
        .route(
            "/api/v1/projects/{project_id}/workflow",
            get(workflow::read).post(workflow::publish),
        )
        .route(
            "/api/v1/projects/{project_id}/profiles",
            get(profiles::list),
        )
        .route(
            "/api/v1/projects/{project_id}/profiles/{role}",
            axum::routing::post(profiles::publish),
        )
        .route("/api/v1/projects/{project_id}/usage", get(usage::read))
        .route("/api/v1/projects/{project_id}/events", get(events::read))
        .route(
            "/api/v1/projects/{project_id}/incidents",
            get(incidents::read),
        )
        .route(
            "/api/v1/projects/{project_id}/source-revision",
            get(runs::source_revision),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/attempts",
            get(reads::attempts),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/delivery",
            get(reads::delivery),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/evidence",
            get(release::run_evidence),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/observation",
            get(release_observation::read),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/rollback",
            get(release_rollback::read),
        )
        .route(
            "/api/v1/projects/{project_id}/release-targets/{target}/rollback-statements",
            axum::routing::post(release_rollback::record),
        )
        .route(
            "/api/v1/projects/{project_id}/release-candidates",
            get(release::candidates),
        )
        .route(
            "/api/v1/projects/{project_id}/release-targets",
            get(release_targets::list).post(release_targets::save),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}",
            get(runs::read),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/graph",
            get(crate::run_graph::read),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/steps/{node_key}/decision",
            axum::routing::post(decisions::decide),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/approval/{node_key}",
            get(release_approval::view),
        )
        .route(
            "/api/v1/projects/{project_id}/runs/{run_id}/approval/{node_key}/revoke",
            axum::routing::post(release_approval::revoke),
        )
        .route(
            "/api/v1/machine/release/claim",
            axum::routing::post(release_guard::claim),
        )
        .route(
            "/api/v1/machine/release/report",
            axum::routing::post(release_guard::report),
        )
        .route(
            "/api/v1/webhooks/github",
            axum::routing::post(machine::webhook),
        )
        .route(
            "/api/v1/machine/ci-results",
            axum::routing::post(machine::ci_results),
        )
        .route(
            "/api/v1/machine/release-evidence",
            axum::routing::post(release_evidence::post),
        )
        .route(
            "/api/v1/agent/attempts/{attempt_id}/heartbeat",
            axum::routing::post(machine::heartbeat),
        )
        .route("/healthz", get(health::healthz))
        .route(
            "/api/v1/projects/{project_id}/runs",
            axum::routing::post(runs::start),
        )
}
