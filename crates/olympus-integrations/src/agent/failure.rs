//! Classifies a finished run. The first rule that matches wins.

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::agent_contract::{AdapterFailure, ConfigProblem};
use serde_json::Value;

const AUTH_TEXTS: [&str; 10] = [
    "not logged in",
    "please run /login",
    "login expired",
    "oauth token revoked",
    "oauth session expired",
    "token has expired",
    "invalid api key",
    "failed to authenticate",
    "invalid authentication credentials",
    "authentication_error",
];
const QUOTA_TEXTS: [&str; 2] = ["you've hit your", "usage limit reached"];

/// What the stream said that decides the failure. Assistant and tool text is not part of it.
#[derive(Debug, Default)]
pub(super) struct Signals {
    /// An MCP server or a hook of the target repository was loaded.
    pub project_settings: bool,
    /// The last `rate_limit_event` with status `rejected`, with its reset time.
    pub rejected_limit: Option<Option<i64>>,
    /// The last `result` event.
    pub result: Option<Value>,
}

/// `--flag` of `unknown option '--flag'`.
fn unknown_option(stderr: &str) -> Option<&str> {
    let (_, rest) = stderr.split_once("unknown option '")?;
    rest.split_once('\'').map(|(flag, _)| flag)
}

pub(super) fn classify(
    signals: &Signals,
    stderr: &str,
    exit_code: Option<i32>,
    now: DateTime<Utc>,
) -> Option<AdapterFailure> {
    let unsupported = |feature: &str| {
        AdapterFailure::Configuration(ConfigProblem::UnsupportedFeature(feature.to_owned()))
    };
    if signals.project_settings {
        return Some(unsupported("project_settings_loaded"));
    }
    let field = |name: &str| signals.result.as_ref().and_then(|result| result.get(name));
    let is_error = field("is_error").and_then(Value::as_bool) == Some(true);
    let subtype = field("subtype").and_then(Value::as_str).unwrap_or_default();
    let result_text = field("result").and_then(Value::as_str);
    let exited_badly = exit_code != Some(0);

    let texts: Vec<String> = [
        result_text.filter(|_| is_error),
        exited_badly.then_some(stderr),
    ]
    .into_iter()
    .flatten()
    .map(str::to_ascii_lowercase)
    .collect();
    let says = |needles: &[&str]| {
        texts
            .iter()
            .any(|text| needles.iter().any(|needle| text.contains(needle)))
    };

    if field("api_error_status").and_then(Value::as_u64) == Some(401) || says(&AUTH_TEXTS) {
        return Some(AdapterFailure::AuthExpired);
    }
    let succeeded = signals.result.is_some() && !is_error && subtype == "success" && !exited_badly;
    if (signals.rejected_limit.is_some() && !succeeded) || says(&QUOTA_TEXTS) {
        let reset_at = signals
            .rejected_limit
            .flatten()
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
            .filter(|at| *at > now && *at <= now + TimeDelta::days(7));
        return Some(AdapterFailure::QuotaExhausted { reset_at });
    }
    if let Some(flag) = unknown_option(stderr) {
        return Some(unsupported(flag));
    }
    if subtype == "error_max_turns" {
        return Some(AdapterFailure::TurnLimit);
    }
    if succeeded {
        return None;
    }
    let message = match (result_text, stderr.trim(), exit_code) {
        (Some(text), _, _) if is_error => text.to_owned(),
        (_, errors, _) if !errors.is_empty() => errors.to_owned(),
        _ if signals.result.is_none() => "the stream has no result event".to_owned(),
        (_, _, Some(code)) if code != 0 => format!("exit code {code}"),
        _ => format!("result subtype {subtype}"),
    };
    Some(AdapterFailure::Execution(message))
}
