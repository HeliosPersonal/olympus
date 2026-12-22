#[derive(Clone, serde::Deserialize)]
pub struct GithubPin {
    pub repository: String,
    pub git_ref: String,
    pub workflow: String,
    pub environment: Option<String>,
    pub project_id: olympus_domain::ids::ProjectId,
}

/// Why the identity settings were rejected. The text reaches the startup log.
#[derive(Debug, thiserror::Error)]
pub enum AuthConfigError {
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("missing {0}")]
    Missing(&'static str),
    #[error("missing or invalid {0}")]
    MissingOrInvalid(&'static str),
    #[error("invalid HTTPS URL for {0}")]
    InvalidHttpsUrl(&'static str),
    #[error("invalid agent token key length")]
    AgentTokenKeyLength,
}

#[derive(Clone)]
pub struct AuthConfig {
    pub allowed_hosts: Vec<String>,
    pub github_webhook_secret: Option<String>,
    /// Accepted beside the current one while the secret is changed.
    pub github_webhook_secret_previous: Option<String>,
    pub agent_token_key: Option<Vec<u8>>,
    pub github_issuer: String,
    pub github_audience: Option<String>,
    pub github_jwks_url: Option<String>,
    pub github_pins: Vec<GithubPin>,
    pub trusted_proxy_cidrs: Vec<ipnet::IpNet>,
    pub rate_limits: std::sync::Arc<crate::auth::limits::TokenBucket>,
    pub production: bool,
    pub cf_access_issuer: Option<String>,
    pub cf_access_aud: Option<String>,
    pub cf_access_jwks_url: Option<String>,
    pub public_origin: Option<String>,
    pub owner_claim_subject: Option<String>,
    pub oidc_client_id: Option<String>,
    pub oidc_authorize_url: Option<String>,
    pub oidc_issuer: Option<String>,
    pub oidc_client_secret: Option<String>,
    pub oidc_token_url: Option<String>,
    pub oidc_jwks_url: Option<String>,
}

impl AuthConfig {
    pub fn from_lookup<F>(lookup: F) -> Result<Self, AuthConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let env = lookup("OLYMPUS_ENV").unwrap_or_else(|| "production".to_owned());
        if env != "production" && env != "development" {
            return Err(AuthConfigError::Invalid("OLYMPUS_ENV"));
        }
        if env == "production" {
            if lookup("OLYMPUS_WEBHOOK_INGRESS_ATTESTATION").as_deref()
                != Some("authenticated-source-and-protected-headers")
            {
                return Err(AuthConfigError::MissingOrInvalid(
                    "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION",
                ));
            }
            for key in [
                "OLYMPUS_PUBLIC_ORIGIN",
                "OLYMPUS_ALLOWED_HOSTS",
                "OLYMPUS_OIDC_ISSUER",
                "OLYMPUS_OIDC_CLIENT_ID",
                "OLYMPUS_OIDC_CLIENT_SECRET",
                "OLYMPUS_OIDC_AUTHORIZE_URL",
                "OLYMPUS_OIDC_TOKEN_URL",
                "OLYMPUS_OIDC_JWKS_URL",
                "OLYMPUS_CF_ACCESS_ISSUER",
                "OLYMPUS_CF_ACCESS_AUD",
                "OLYMPUS_CF_ACCESS_JWKS_URL",
                "OLYMPUS_TRUSTED_PROXY_CIDRS",
            ] {
                if lookup(key).is_none_or(|value| value.trim().is_empty()) {
                    return Err(AuthConfigError::Missing(key));
                }
            }
            for key in [
                "OLYMPUS_PUBLIC_ORIGIN",
                "OLYMPUS_OIDC_ISSUER",
                "OLYMPUS_OIDC_AUTHORIZE_URL",
                "OLYMPUS_OIDC_TOKEN_URL",
                "OLYMPUS_OIDC_JWKS_URL",
                "OLYMPUS_CF_ACCESS_ISSUER",
                "OLYMPUS_CF_ACCESS_JWKS_URL",
                "OLYMPUS_GITHUB_OIDC_ISSUER",
                "OLYMPUS_GITHUB_OIDC_JWKS_URL",
            ] {
                if let Some(value) = lookup(key) {
                    let valid = url::Url::parse(&value).is_ok_and(|url| {
                        url.scheme() == "https"
                            && url.host_str().is_some()
                            && url.username().is_empty()
                            && url.password().is_none()
                    });
                    if !valid {
                        return Err(AuthConfigError::InvalidHttpsUrl(key));
                    }
                }
            }
        }
        let allowed_hosts = lookup("OLYMPUS_ALLOWED_HOSTS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|host| !host.is_empty())
            .map(str::to_owned)
            .collect();
        let trusted_proxy_cidrs = lookup("OLYMPUS_TRUSTED_PROXY_CIDRS")
            .unwrap_or_else(|| "127.0.0.1/32,::1/128".into())
            .split(',')
            .map(|s| {
                s.trim()
                    .parse()
                    .map_err(|_| AuthConfigError::Invalid("trusted proxy CIDR"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let agent_token_key = match lookup("OLYMPUS_AGENT_TOKEN_KEY") {
            Some(key) => {
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(key)
                    .map_err(|_| AuthConfigError::Invalid("agent token key"))?;
                if bytes.len() != 32 {
                    return Err(AuthConfigError::AgentTokenKeyLength);
                }
                Some(bytes)
            }
            None => None,
        };
        Ok(Self {
            allowed_hosts,
            github_webhook_secret: lookup("OLYMPUS_GITHUB_WEBHOOK_SECRET")
                .filter(|secret| !secret.trim().is_empty()),
            github_webhook_secret_previous: lookup("OLYMPUS_GITHUB_WEBHOOK_SECRET_PREVIOUS")
                .filter(|secret| !secret.trim().is_empty()),
            agent_token_key,
            github_issuer: lookup("OLYMPUS_GITHUB_OIDC_ISSUER")
                .unwrap_or_else(|| "https://token.actions.githubusercontent.com".into()),
            github_audience: lookup("OLYMPUS_GITHUB_OIDC_AUDIENCE"),
            github_jwks_url: lookup("OLYMPUS_GITHUB_OIDC_JWKS_URL"),
            github_pins: serde_json::from_str(
                &lookup("OLYMPUS_GITHUB_PINS").unwrap_or_else(|| "[]".into()),
            )
            .map_err(|_| AuthConfigError::Invalid("GitHub pins"))?,
            trusted_proxy_cidrs,
            rate_limits: std::sync::Arc::new(crate::auth::limits::TokenBucket::default()),
            production: env == "production",
            cf_access_issuer: lookup("OLYMPUS_CF_ACCESS_ISSUER"),
            cf_access_aud: lookup("OLYMPUS_CF_ACCESS_AUD"),
            cf_access_jwks_url: lookup("OLYMPUS_CF_ACCESS_JWKS_URL"),
            public_origin: lookup("OLYMPUS_PUBLIC_ORIGIN"),
            owner_claim_subject: lookup("OLYMPUS_OWNER_CLAIM_SUBJECT"),
            oidc_client_id: lookup("OLYMPUS_OIDC_CLIENT_ID"),
            oidc_authorize_url: lookup("OLYMPUS_OIDC_AUTHORIZE_URL"),
            oidc_issuer: lookup("OLYMPUS_OIDC_ISSUER"),
            oidc_client_secret: lookup("OLYMPUS_OIDC_CLIENT_SECRET"),
            oidc_token_url: lookup("OLYMPUS_OIDC_TOKEN_URL"),
            oidc_jwks_url: lookup("OLYMPUS_OIDC_JWKS_URL"),
        })
    }
}
