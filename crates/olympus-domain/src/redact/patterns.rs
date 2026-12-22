//! Detectors of secrets that nobody registered.

use std::{borrow::Cow, sync::LazyLock};

use regex::Regex;

/// Applied in this order.
const KINDS: [(&str, &str); 8] = [
    (
        "private_key",
        r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
    ),
    ("anthropic_key", r"sk-ant-[A-Za-z0-9_-]{20,}"),
    ("openai_key", r"sk-[A-Za-z0-9_-]{32,}"),
    (
        "github_token",
        r"gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{50,}",
    ),
    (
        "jwt",
        r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
    ),
    ("bearer", r"(?i)bearer\s+[A-Za-z0-9._~+/=-]{16,}"),
    ("aws_access_key", r"AKIA[0-9A-Z]{16}"),
    ("slack_token", r"xox[abprs]-[A-Za-z0-9-]{10,}"),
];

static PATTERNS: LazyLock<Vec<(String, Regex)>> = LazyLock::new(|| {
    KINDS
        .iter()
        .map(|(kind, pattern)| {
            let regex = Regex::new(pattern).expect("a fixed secret pattern compiles");
            (format!("[REDACTED:{kind}]"), regex)
        })
        .collect()
});

pub(super) fn redact(mut text: String) -> String {
    for (marker, regex) in PATTERNS.iter() {
        if let Cow::Owned(replaced) = regex.replace_all(&text, marker.as_str()) {
            text = replaced;
        }
    }
    text
}
