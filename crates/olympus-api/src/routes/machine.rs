use crate::{
    app::AppState,
    auth::config::AuthConfig,
    error::{error, rate_limited},
};
use axum::{
    Json,
    body::Bytes,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use hmac::{Hmac, KeyInit, Mac};
use olympus_app::{execution::ExecutionError, webhooks::GithubDelivery};
use olympus_domain::{
    storage::claims::{ClaimConfig, ClaimRef},
    tools::parse_event,
};
use sha2::{Digest, Sha256};
fn source_key(
    config: &AuthConfig,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
) -> String {
    match peer.map(|p| p.0.0.ip()) {
        Some(ip)
            if config
                .trusted_proxy_cidrs
                .iter()
                .any(|net| net.contains(&ip)) =>
        {
            headers
                .get("cf-connecting-ip")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<std::net::IpAddr>().ok())
                .unwrap_or(ip)
                .to_string()
        }
        Some(ip) => ip.to_string(),
        None => "unknown".into(),
    }
}
fn source_limit(
    config: &AuthConfig,
    class: &str,
    peer: Option<axum::Extension<ConnectInfo<std::net::SocketAddr>>>,
    headers: &HeaderMap,
    burst: f64,
) -> Option<Response> {
    config
        .rate_limits
        .consume(
            &format!("{class}:{}", source_key(config, peer, headers)),
            120.0,
            burst,
        )
        .err()
        .map(rate_limited)
}
pub async fn ingress_limit(
    State(config): State<AuthConfig>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = request.uri().path();
    let (class, burst) = if path == "/api/v1/webhooks/github" {
        ("webhook", 30.0)
    } else if path == "/api/v1/machine/ci-results" {
        ("ci-source", 100.0)
    } else if path.starts_with("/api/v1/agent/attempts/") {
        ("attempt-source", 100.0)
    } else {
        return next.run(request).await;
    };
    let peer = request
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .cloned()
        .map(axum::Extension);
    if class == "webhook"
        && config.production
        && !peer.as_ref().is_some_and(|p| {
            config
                .trusted_proxy_cidrs
                .iter()
                .any(|net| net.contains(&p.0.0.ip()))
        })
    {
        return error(StatusCode::FORBIDDEN, "untrusted_ingress");
    }
    if let Some(response) = source_limit(&config, class, peer, request.headers(), burst) {
        return response;
    }
    next.run(request).await
}
/// Whether `signature` is the HMAC of the body with the secret, compared in constant time.
fn signed_with(secret: &str, body: &[u8], signature: &[u8]) -> bool {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(signature).is_ok()
}
pub async fn webhook(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(config) = config else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    let Some(secret) = config.github_webhook_secret.as_deref() else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    let signature = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("sha256="))
        .and_then(|v| hex::decode(v).ok());
    let Some(signature) = signature else {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    };
    let previous = config.github_webhook_secret_previous.as_deref();
    let verified = std::iter::once(secret)
        .chain(previous)
        .any(|secret| signed_with(secret, &body, &signature));
    if !verified {
        return error(StatusCode::UNAUTHORIZED, "invalid_signature");
    }
    let Some(delivery) = headers
        .get("x-github-delivery")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 200)
    else {
        return error(StatusCode::BAD_REQUEST, "invalid_delivery");
    };
    let Some(event) = headers
        .get("x-github-event")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 200)
    else {
        return error(StatusCode::BAD_REQUEST, "invalid_event");
    };
    let hash = Sha256::digest(&body).to_vec();
    // A body that is not JSON is stored and changes nothing.
    let change = serde_json::from_slice(&body)
        .ok()
        .and_then(|payload| parse_event(event, &payload));
    let received = GithubDelivery {
        id: delivery,
        event,
        payload_sha256: &hash,
        change: change.as_ref(),
    };
    match state.webhooks.receive_github(&received).await {
        Ok(true) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({"status":"accepted"})),
        )
            .into_response(),
        Ok(false) => Json(serde_json::json!({"status":"duplicate"})).into_response(),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

#[derive(serde::Deserialize)]
pub struct CiBody {
    run_id: olympus_domain::ids::RunId,
    node_key: String,
    correlation_id: String,
    payload: serde_json::Value,
}
#[derive(serde::Deserialize)]
struct GithubClaims {
    repository: String,
    #[serde(rename = "ref")]
    git_ref: String,
    job_workflow_ref: String,
    environment: Option<String>,
}
pub async fn ci_results(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Response {
    let Some(config) = config else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let Some(token) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let (Some(audience), Some(url)) = (&config.github_audience, &config.github_jwks_url) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let header = match jsonwebtoken::decode_header(token) {
        Ok(header)
            if matches!(
                header.alg,
                jsonwebtoken::Algorithm::RS256 | jsonwebtoken::Algorithm::ES256
            ) =>
        {
            header
        }
        _ => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let Some(kid) = header.kid else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let key = match crate::auth::jwks::key(url, &kid).await {
        Ok(key) => key,
        Err(_) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let mut validation = jsonwebtoken::Validation::new(header.alg);
    validation.set_issuer(&[&config.github_issuer]);
    validation.set_audience(&[audience]);
    validation.leeway = 60;
    validation.validate_nbf = true;
    let claims = match jsonwebtoken::decode::<GithubClaims>(token, &key, &validation) {
        Ok(data) => data.claims,
        Err(_) => return error(StatusCode::UNAUTHORIZED, "unauthenticated"),
    };
    let Some(pin) = config.github_pins.iter().find(|p| {
        p.repository == claims.repository
            && p.git_ref == claims.git_ref
            && p.workflow == claims.job_workflow_ref
            && p.environment == claims.environment
    }) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let key = format!(
        "ci:{}:{}:{}:{:?}",
        pin.repository, pin.git_ref, pin.workflow, pin.environment
    );
    if let Err(retry) = config.rate_limits.consume(&key, 30.0, 10.0) {
        return rate_limited(retry);
    }
    let body: CiBody = match axum::body::to_bytes(request.into_body(), 65_536).await {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(body) => body,
            Err(_) => return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request"),
        },
        Err(_) => return error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
    };
    use olympus_app::runs::{NewSignal, SignalError};
    use olympus_domain::workflow::signals::{SignalKind, SignalOutcome};
    let signal = NewSignal {
        project_id: pin.project_id,
        run_id: body.run_id,
        node_key: body.node_key,
        iteration: None,
        correlation_id: body.correlation_id,
        kind: SignalKind::Callback,
        source: olympus_domain::domain::actor::Actor::Machine(format!(
            "github-oidc:{}",
            pin.repository
        )),
        payload: body.payload,
    };
    match state.runs.record_signal(signal).await {
        Ok(SignalOutcome::Recorded { signal_id, .. }) => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({"signal_id":signal_id,"status":"accepted"})),
        )
            .into_response(),
        Ok(SignalOutcome::Duplicate { .. }) => {
            Json(serde_json::json!({"status":"duplicate"})).into_response()
        }
        Ok(SignalOutcome::AlreadySettled) => {
            Json(serde_json::json!({"status":"already_settled"})).into_response()
        }
        Err(SignalError::PayloadTooLarge) => {
            error(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large")
        }
        Err(SignalError::Rejected(_)) => error(StatusCode::NOT_FOUND, "unknown_correlation"),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

pub async fn heartbeat(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    axum::extract::Path(attempt): axum::extract::Path<olympus_domain::ids::AttemptId>,
    headers: HeaderMap,
) -> Response {
    let Some(config) = config else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let (Some(key), Some(token)) = (
        config.agent_token_key.as_deref(),
        headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer ")),
    ) else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    let Some(fencing_token) =
        crate::auth::machine::agent_token::verify(key, token, attempt, state.clock.now())
    else {
        return error(StatusCode::UNAUTHORIZED, "unauthenticated");
    };
    if let Err(retry) = config
        .rate_limits
        .consume(&format!("attempt:{attempt}"), 120.0, 20.0)
    {
        return rate_limited(retry);
    }
    let step = match state.attempt_directory.find(attempt).await {
        Ok(Some(row))
            if row.attempt_fencing_token == fencing_token && row.attempt_status == "started" =>
        {
            row.step_id
        }
        Ok(_) => return error(StatusCode::CONFLICT, "stale_fence"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let claim = ClaimRef {
        step_id: step,
        fencing_token,
    };
    match state
        .work_queue
        .heartbeat(&claim, &ClaimConfig::default())
        .await
    {
        Ok(outcome) => Json(serde_json::json!({"lease_expires_at":outcome.lease_expires_at,"cancel_requested":outcome.cancel_requested})).into_response(),
        Err(ExecutionError::Stale(_) | ExecutionError::LeaseExpired(_)) => {
            error(StatusCode::CONFLICT, "stale_fence")
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}
