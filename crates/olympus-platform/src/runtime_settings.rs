//! Shared required-setting catalogue used by the process entry points.

#[derive(Clone, Copy)]
pub enum Binary {
    Api,
    Orchestrator,
    Admin,
}

const API: &[&str] = &[
    "OLYMPUS_DATABASE_URL",
    "OLYMPUS_ARTIFACT_ROOT",
    "OLYMPUS_AGENT_TOKEN_KEY",
    "OLYMPUS_REPO_CACHE",
    "OLYMPUS_WORKTREE_ROOT",
    "OLYMPUS_WEBHOOK_INGRESS_ATTESTATION",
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
const ORCHESTRATOR: &[&str] = &[
    "OLYMPUS_DATABASE_URL",
    "OLYMPUS_ARTIFACT_ROOT",
    "OLYMPUS_REPO_CACHE",
    "OLYMPUS_WORKTREE_ROOT",
    "OLYMPUS_DELIVERY_SCRATCH_ROOT",
    "OLYMPUS_GITHUB_APP_ID",
    "OLYMPUS_GITHUB_APP_INSTALLATION_ID",
    "OLYMPUS_GITHUB_APP_PRIVATE_KEY",
    "OLYMPUS_GITHUB_REPOSITORIES",
    "OLYMPUS_AGENT_TOKEN_KEY",
    "OLYMPUS_AGENT_IMAGE",
    "OLYMPUS_AGENT_API_IP",
    "OLYMPUS_AGENT_PROXY_IP",
];
const ADMIN: &[&str] = &["OLYMPUS_DATABASE_URL"];

/// The first missing or empty required name; never returns a value.
pub fn missing(binary: Binary, get: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    let live = matches!(binary, Binary::Admin)
        || get("OLYMPUS_ENV").as_deref().unwrap_or(
            default_value(binary, "OLYMPUS_ENV").expect("catalogued environment default"),
        ) == "production";
    if !live && !matches!(binary, Binary::Admin) {
        return None;
    }
    let required = match binary {
        Binary::Api => API,
        Binary::Orchestrator => ORCHESTRATOR,
        Binary::Admin => ADMIN,
    };
    required
        .iter()
        .copied()
        .find(|name| get(name).is_none_or(|value| value.trim().is_empty()))
        .or_else(|| {
            (matches!(binary, Binary::Orchestrator)
                && get("OLYMPUS_OPENOBSERVE_URL").is_some_and(|value| !value.trim().is_empty())
                && get("OLYMPUS_OPENOBSERVE_AUTH").is_none_or(|value| value.trim().is_empty()))
            .then_some("OLYMPUS_OPENOBSERVE_AUTH")
        })
}

const DB_NAMES: &str = "OLYMPUS_DATABASE_URL OLYMPUS_DB_POOL_MAX OLYMPUS_DB_POOL_MIN OLYMPUS_DB_ACQUIRE_TIMEOUT_MS OLYMPUS_DB_IDLE_TIMEOUT_MS OLYMPUS_DB_MAX_LIFETIME_MS";
const TELEMETRY_NAMES: &str = "RUST_LOG OLYMPUS_LOG_FORMAT OTEL_EXPORTER_OTLP_ENDPOINT OTEL_SDK_DISABLED OTEL_RESOURCE_ATTRIBUTES OTEL_SERVICE_NAME";
const API_NAMES: &str = "OLYMPUS_ENV OLYMPUS_API_BIND OLYMPUS_AGENT_API_BIND OLYMPUS_ARTIFACT_ROOT OLYMPUS_ARTIFACT_MAX_BYTES OLYMPUS_REPO_CACHE OLYMPUS_WORKTREE_ROOT OLYMPUS_BUNDLE_MAX_BYTES OLYMPUS_AGENT_TOKEN_KEY OLYMPUS_OWNER_CHANNEL_KEY OLYMPUS_OWNER_CLAIM_SUBJECT OLYMPUS_TELEGRAM_BOT_USERNAME OLYMPUS_GITHUB_WEBHOOK_SECRET OLYMPUS_GITHUB_WEBHOOK_SECRET_PREVIOUS OLYMPUS_GITHUB_OIDC_ISSUER OLYMPUS_GITHUB_OIDC_AUDIENCE OLYMPUS_GITHUB_OIDC_JWKS_URL OLYMPUS_GITHUB_PINS OLYMPUS_PUBLIC_ORIGIN OLYMPUS_ALLOWED_HOSTS OLYMPUS_OIDC_ISSUER OLYMPUS_OIDC_CLIENT_ID OLYMPUS_OIDC_CLIENT_SECRET OLYMPUS_OIDC_AUTHORIZE_URL OLYMPUS_OIDC_TOKEN_URL OLYMPUS_OIDC_JWKS_URL OLYMPUS_CF_ACCESS_ISSUER OLYMPUS_CF_ACCESS_AUD OLYMPUS_CF_ACCESS_JWKS_URL OLYMPUS_TRUSTED_PROXY_CIDRS OLYMPUS_WEBHOOK_INGRESS_ATTESTATION OLYMPUS_FIXTURE_COST";
const ORCH_NAMES: &str = "OLYMPUS_ENV OLYMPUS_ORCH_TICK_MS OLYMPUS_ORCH_WORKER_ID OLYMPUS_ORCH_SLOTS OLYMPUS_ORCH_EXECUTOR OLYMPUS_FIXTURE_EXECUTOR_MS OLYMPUS_SEMANTICS_CURRENT OLYMPUS_SEMANTICS_SUPPORTED OLYMPUS_CLAIM_LEASE_MS OLYMPUS_CLAIM_HEARTBEAT_MS OLYMPUS_ARTIFACT_ROOT OLYMPUS_ARTIFACT_VOLUME_CAPACITY_BYTES OLYMPUS_BACKUP_ROOT OLYMPUS_RELEASE_DISPATCH OLYMPUS_OPENOBSERVE_URL OLYMPUS_OPENOBSERVE_ORG OLYMPUS_OPENOBSERVE_AUTH OLYMPUS_GITHUB_APP_ID OLYMPUS_GITHUB_APP_INSTALLATION_ID OLYMPUS_GITHUB_APP_PRIVATE_KEY OLYMPUS_GITHUB_REPOSITORIES OLYMPUS_GITHUB_API_URL OLYMPUS_GITHUB_GIT_URL OLYMPUS_REPO_CACHE OLYMPUS_WORKTREE_ROOT OLYMPUS_BUNDLE_MAX_BYTES OLYMPUS_DELIVERY_SCRATCH_ROOT OLYMPUS_AGENT_TOKEN_KEY OLYMPUS_AGENT_NAMESPACE OLYMPUS_AGENT_IMAGE OLYMPUS_AGENT_JOB_TTL_SECONDS OLYMPUS_AGENT_API_URL OLYMPUS_AGENT_API_IP OLYMPUS_AGENT_PROXY_IP OLYMPUS_AGENT_PROXY_PORT OLYMPUS_FIXTURE_KUBE_URL OLYMPUS_FIXTURE_KUBE_TOKEN_FILE";

/// A literal default shared by readers and the published inventory.
pub fn default_value(binary: Binary, name: &str) -> Option<&'static str> {
    match name {
        "OLYMPUS_DB_POOL_MAX" => Some("8"),
        "OLYMPUS_DB_POOL_MIN" => Some("0"),
        "OLYMPUS_DB_ACQUIRE_TIMEOUT_MS" => Some("5000"),
        "OLYMPUS_DB_IDLE_TIMEOUT_MS" => Some("300000"),
        "OLYMPUS_DB_MAX_LIFETIME_MS" => Some("1800000"),
        "OLYMPUS_ENV" if !matches!(binary, Binary::Admin) => Some("production"),
        "OLYMPUS_API_BIND" => Some("127.0.0.1:8080"),
        "OLYMPUS_ARTIFACT_MAX_BYTES" => Some("268435456"),
        "OLYMPUS_BUNDLE_MAX_BYTES" => Some("209715200"),
        "OLYMPUS_ORCH_TICK_MS" => Some("1000"),
        "OLYMPUS_ORCH_SLOTS" => Some("4"),
        "OLYMPUS_FIXTURE_EXECUTOR_MS" => Some("0"),
        "OLYMPUS_ARTIFACT_VOLUME_CAPACITY_BYTES" => Some("21474836480"),
        "OLYMPUS_OPENOBSERVE_ORG" => Some("default"),
        "OLYMPUS_GITHUB_API_URL" => Some("https://api.github.com"),
        "OLYMPUS_GITHUB_GIT_URL" => Some("https://github.com"),
        "OLYMPUS_GITHUB_OIDC_ISSUER" => Some("https://token.actions.githubusercontent.com"),
        "OLYMPUS_GITHUB_PINS" => Some("[]"),
        "OLYMPUS_TRUSTED_PROXY_CIDRS" => Some("127.0.0.1/32,::1/128"),
        "OLYMPUS_ALLOWED_HOSTS" => Some(""),
        "OLYMPUS_AGENT_NAMESPACE" => Some("olympus-agents"),
        "OLYMPUS_AGENT_JOB_TTL_SECONDS" => Some("3600"),
        "OLYMPUS_AGENT_API_URL" => Some("http://olympus-api.olympus.svc.cluster.local:8080"),
        "OLYMPUS_AGENT_PROXY_PORT" => Some("3128"),
        "RUST_LOG" => Some("info"),
        "OLYMPUS_LOG_FORMAT" => Some("json"),
        _ => None,
    }
}

/// The machine-readable inventory. SDK-owned telemetry variables are marked separately.
pub fn manifest() -> serde_json::Value {
    use serde_json::json;
    fn inventory_default(binary: Binary, name: &str) -> Option<String> {
        use olympus_domain::{
            storage::claims::ClaimConfig,
            workflow::semantics::{CURRENT, SUPPORTED},
        };
        match name {
            "OLYMPUS_CLAIM_LEASE_MS" => Some(ClaimConfig::default().lease_ms.to_string()),
            "OLYMPUS_CLAIM_HEARTBEAT_MS" => Some(ClaimConfig::default().heartbeat_ms.to_string()),
            "OLYMPUS_SEMANTICS_CURRENT" => Some(CURRENT.0.to_string()),
            "OLYMPUS_SEMANTICS_SUPPORTED" => Some(
                SUPPORTED
                    .iter()
                    .map(|version| version.0.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            ),
            _ => default_value(binary, name).map(str::to_owned),
        }
    }
    fn binary(
        binary: Binary,
        names: &str,
        secret_names: &[(&str, &str)],
        projected: &[&str],
    ) -> serde_json::Value {
        let mut env: Vec<_> = names.split_ascii_whitespace().collect();
        env.sort_unstable();
        env.dedup();
        let required = match binary {
            Binary::Api => API,
            Binary::Orchestrator => ORCHESTRATOR,
            Binary::Admin => ADMIN,
        };
        let environment: Vec<_> = env.into_iter().map(|name| json!({"name":name,"required_in_live":required.contains(&name),"default":inventory_default(binary, name),"owner":if name.starts_with("OTEL_") { "opentelemetry_sdk" } else { "application" }})).collect();
        let mut secrets = secret_names.to_vec();
        secrets.sort_unstable_by_key(|(name, _)| *name);
        let secret_keys: Vec<_> = secrets
            .iter()
            .map(|(name, source)| json!({"name":name,"source":source}))
            .collect();
        json!({"environment":environment,"secret_keys":secret_keys,"database_roles":["olympus_app"],"projected_files":projected})
    }
    let api_secrets = [
        ("OLYMPUS_DATABASE_URL", "olympus-secrets/database-url"),
        ("OLYMPUS_AGENT_TOKEN_KEY", "olympus-secrets/agent-token-key"),
        (
            "OLYMPUS_OIDC_CLIENT_SECRET",
            "olympus-secrets/oidc-client-secret",
        ),
        ("OLYMPUS_CF_ACCESS_AUD", "olympus-secrets/cf-access-aud"),
        (
            "OLYMPUS_GITHUB_WEBHOOK_SECRET",
            "olympus-secrets/github-webhook-secret",
        ),
        (
            "OLYMPUS_GITHUB_WEBHOOK_SECRET_PREVIOUS",
            "olympus-secrets/github-webhook-secret-previous",
        ),
        ("OLYMPUS_GITHUB_PINS", "olympus-secrets/github-pins"),
        (
            "OLYMPUS_OWNER_CLAIM_SUBJECT",
            "olympus-secrets/owner-claim-subject",
        ),
        (
            "OLYMPUS_OWNER_CHANNEL_KEY",
            "olympus-secrets/owner-channel-key",
        ),
    ];
    let orch_secrets = [
        ("OLYMPUS_DATABASE_URL", "olympus-secrets/database-url"),
        ("OLYMPUS_AGENT_TOKEN_KEY", "olympus-secrets/agent-token-key"),
        ("OLYMPUS_GITHUB_APP_ID", "olympus-secrets/github-app-id"),
        (
            "OLYMPUS_GITHUB_APP_PRIVATE_KEY",
            "olympus-secrets/github-app-private-key",
        ),
        (
            "OLYMPUS_OPENOBSERVE_AUTH",
            "olympus-secrets/openobserve-auth",
        ),
    ];
    let projected = [
        "/var/run/secrets/kubernetes.io/serviceaccount/ca.crt",
        "/var/run/secrets/kubernetes.io/serviceaccount/token",
    ];
    json!({"schema_version":1,"binaries":{
        "olympus-api":binary(Binary::Api,&format!("{DB_NAMES} {TELEMETRY_NAMES} {API_NAMES}"),&api_secrets,&[]),
        "olympus-orchestrator":binary(Binary::Orchestrator,&format!("{DB_NAMES} {TELEMETRY_NAMES} {ORCH_NAMES}"),&orch_secrets,&projected),
        "olympus-admin":binary(Binary::Admin,DB_NAMES,&[("OLYMPUS_DATABASE_URL","olympus-secrets/database-url")],&[])
    }})
}
