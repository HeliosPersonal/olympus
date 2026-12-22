//! Error text of the identity settings. The strings are what operators see in
//! the startup log (`error = %err` in `main.rs`), so they must not change.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use olympus_api::auth::config::{AuthConfig, AuthConfigError};

/// Builds a lookup function from a fixed list of environment pairs.
fn lookup(pairs: Vec<(&'static str, String)>) -> impl Fn(&str) -> Option<String> {
    move |key: &str| {
        pairs
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.clone())
    }
}

fn rejected(pairs: Vec<(&'static str, String)>) -> AuthConfigError {
    AuthConfig::from_lookup(lookup(pairs))
        .err()
        .expect("configuration must be rejected")
}

/// Every setting that production requires, with a value that passes all checks.
const PRODUCTION_REQUIRED: [&str; 12] = [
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
];

/// The URL settings that production parses as HTTPS URLs.
const PRODUCTION_URLS: [&str; 9] = [
    "OLYMPUS_PUBLIC_ORIGIN",
    "OLYMPUS_OIDC_ISSUER",
    "OLYMPUS_OIDC_AUTHORIZE_URL",
    "OLYMPUS_OIDC_TOKEN_URL",
    "OLYMPUS_OIDC_JWKS_URL",
    "OLYMPUS_CF_ACCESS_ISSUER",
    "OLYMPUS_CF_ACCESS_JWKS_URL",
    "OLYMPUS_GITHUB_OIDC_ISSUER",
    "OLYMPUS_GITHUB_OIDC_JWKS_URL",
];

fn valid_value(key: &str) -> String {
    match key {
        "OLYMPUS_TRUSTED_PROXY_CIDRS" => "127.0.0.1/32".to_owned(),
        _ => "https://identity.example".to_owned(),
    }
}

/// A production configuration that passes every check, except the setting `overridden`.
fn production_pairs(overridden: Option<(&'static str, String)>) -> Vec<(&'static str, String)> {
    let mut pairs = vec![
        ("OLYMPUS_ENV", "production".to_owned()),
        (
            "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION",
            "authenticated-source-and-protected-headers".to_owned(),
        ),
    ];
    for key in PRODUCTION_REQUIRED {
        pairs.push((key, valid_value(key)));
    }
    if let Some((key, value)) = overridden {
        pairs.retain(|(name, _)| *name != key);
        pairs.push((key, value));
    }
    pairs
}

fn development_pairs(extra: (&'static str, String)) -> Vec<(&'static str, String)> {
    vec![("OLYMPUS_ENV", "development".to_owned()), extra]
}

#[test]
fn auth_config_errors_keep_their_text() {
    assert_eq!(
        rejected(vec![("OLYMPUS_ENV", "staging".to_owned())]).to_string(),
        "invalid OLYMPUS_ENV"
    );

    assert_eq!(
        rejected(vec![("OLYMPUS_ENV", "production".to_owned())]).to_string(),
        "missing or invalid OLYMPUS_WEBHOOK_INGRESS_ATTESTATION"
    );

    for key in PRODUCTION_REQUIRED {
        let mut pairs = production_pairs(None);
        pairs.retain(|(name, _)| *name != key);
        assert_eq!(
            rejected(pairs).to_string(),
            format!("missing {key}"),
            "missing setting {key}"
        );
    }

    for key in PRODUCTION_URLS {
        let error = rejected(production_pairs(Some((
            key,
            "http://identity.example/path".to_owned(),
        ))));
        assert_eq!(
            error.to_string(),
            format!("invalid HTTPS URL for {key}"),
            "non-HTTPS setting {key}"
        );
    }

    assert_eq!(
        rejected(development_pairs((
            "OLYMPUS_TRUSTED_PROXY_CIDRS",
            "not-a-cidr".to_owned()
        )))
        .to_string(),
        "invalid trusted proxy CIDR"
    );

    assert_eq!(
        rejected(development_pairs((
            "OLYMPUS_AGENT_TOKEN_KEY",
            "not base64!".to_owned()
        )))
        .to_string(),
        "invalid agent token key"
    );

    assert_eq!(
        rejected(development_pairs((
            "OLYMPUS_AGENT_TOKEN_KEY",
            STANDARD.encode([0_u8; 16])
        )))
        .to_string(),
        "invalid agent token key length"
    );

    assert_eq!(
        rejected(development_pairs((
            "OLYMPUS_GITHUB_PINS",
            "not json".to_owned()
        )))
        .to_string(),
        "invalid GitHub pins"
    );
}
