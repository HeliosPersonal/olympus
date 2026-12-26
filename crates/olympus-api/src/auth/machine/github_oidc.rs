//! Verification of a GitHub Actions OIDC token against the pinned producers.

use axum::http::HeaderMap;
use serde_json::Value;

use crate::auth::config::{AuthConfig, GithubPin};

#[derive(serde::Deserialize)]
pub(crate) struct GithubClaims {
    repository: String,
    #[serde(rename = "ref")]
    git_ref: String,
    job_workflow_ref: String,
    environment: Option<String>,
    /// Kept untyped so that only the routes that need them judge their type.
    pub(crate) run_id: Option<Value>,
    pub(crate) run_attempt: Option<Value>,
}

/// The claims of the bearer token and the pin they match, `None` for anything else.
pub(crate) async fn verify<'a>(
    config: &'a AuthConfig,
    headers: &HeaderMap,
) -> Option<(GithubClaims, &'a GithubPin)> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))?;
    let (Some(audience), Some(url)) = (&config.github_audience, &config.github_jwks_url) else {
        return None;
    };
    let header = jsonwebtoken::decode_header(token).ok().filter(|header| {
        matches!(
            header.alg,
            jsonwebtoken::Algorithm::RS256 | jsonwebtoken::Algorithm::ES256
        )
    })?;
    let key = crate::auth::jwks::key(url, header.kid.as_deref()?)
        .await
        .ok()?;
    let mut validation = jsonwebtoken::Validation::new(header.alg);
    validation.set_issuer(&[&config.github_issuer]);
    validation.set_audience(&[audience]);
    // A token that leaves out the issuer or the audience is not checked for it otherwise.
    validation.set_required_spec_claims(&["exp", "iss", "aud"]);
    validation.leeway = 60;
    validation.validate_nbf = true;
    let claims = jsonwebtoken::decode::<GithubClaims>(token, &key, &validation)
        .ok()?
        .claims;
    let pin = config.github_pins.iter().find(|p| {
        p.repository == claims.repository
            && p.git_ref == claims.git_ref
            && p.workflow == claims.job_workflow_ref
            && p.environment == claims.environment
    })?;
    Some((claims, pin))
}
