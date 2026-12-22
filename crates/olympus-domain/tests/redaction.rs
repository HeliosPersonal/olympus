//! Acceptance tests for write-time redaction (AC-03, T3).

use std::sync::Arc;

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use olympus_domain::redact::{Redactor, SecretRegistry, Surface};
use serde_json::json;

/// Holds characters that JSON escapes, and its base64 needs `+`, `/` and padding.
const VALUE: &str = "pw \"q\"\\>>>???>>>?";

const SURFACES: [Surface; 4] = [
    Surface::Transcript,
    Surface::Span,
    Surface::PullRequestBody,
    Surface::OutboxMessage,
];

fn redactor(secrets: &[(&str, &str)]) -> Redactor {
    let registry = SecretRegistry::new();
    for (label, value) in secrets {
        registry.register(label, value);
    }
    Redactor {
        registry: Arc::new(registry),
    }
}

/// RFC 3986 percent-encoding of everything but the unreserved characters.
fn percent(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[test]
fn registered_values_and_variants_are_redacted() {
    let registry = SecretRegistry::default();
    assert!(registry.is_empty());
    registry.register("short", "1234567");
    assert_eq!(registry.len(), 0);
    registry.register("eight", "12345678");
    assert_eq!(registry.len(), 1);
    assert!(!registry.is_empty());

    let redactor = redactor(&[("api", VALUE), ("short", "1234567")]);
    let quoted = serde_json::to_string(VALUE).expect("a string serializes");
    let variants = [
        ("plain", VALUE.to_owned()),
        ("json escaped", quoted[1..quoted.len() - 1].to_owned()),
        ("base64", STANDARD.encode(VALUE)),
        ("base64 no padding", STANDARD_NO_PAD.encode(VALUE)),
        ("base64 url", URL_SAFE.encode(VALUE)),
        ("base64 url no padding", URL_SAFE_NO_PAD.encode(VALUE)),
        ("percent", percent(VALUE)),
    ];
    for (name, variant) in variants {
        assert_eq!(
            redactor.redact(Surface::Transcript, &format!("a {variant} b")),
            "a [REDACTED:api] b",
            "{name}"
        );
    }
    assert_eq!(
        redactor.redact(Surface::Transcript, "a 1234567 b"),
        "a 1234567 b",
        "a value under 8 bytes is not registered"
    );
}

#[test]
fn pattern_table() {
    let redactor = redactor(&[]);
    let chars = |n: usize| "abcdefghij".chars().cycle().take(n).collect::<String>();
    let upper = |n: usize| "ABCDEFGH23".chars().cycle().take(n).collect::<String>();
    let pem = |newline: &str| {
        format!(
            "-----BEGIN RSA PRIVATE KEY-----{newline}{}{newline}-----END RSA PRIVATE KEY-----",
            chars(64)
        )
    };
    let matches = [
        ("private_key", pem("\n")),
        ("private_key", pem("\\n")),
        ("anthropic_key", format!("sk-ant-{}", chars(20))),
        ("anthropic_key", format!("sk-ant-api03-{}", chars(60))),
        ("openai_key", format!("sk-{}", chars(32))),
        ("github_token", format!("ghp_{}", chars(36))),
        ("github_token", format!("ghs_{}", chars(36))),
        ("github_token", format!("github_pat_{}", chars(50))),
        ("jwt", format!("eyJ{0}.{0}.{0}", chars(8))),
        ("bearer", format!("Bearer {}", chars(16))),
        ("bearer", format!("bEaReR {}", chars(16))),
        ("aws_access_key", format!("AKIA{}", upper(16))),
        ("slack_token", format!("xoxb-{}", chars(10))),
    ];
    for (kind, secret) in matches {
        assert_eq!(
            redactor.redact(Surface::Transcript, &format!("x {secret} y")),
            format!("x [REDACTED:{kind}] y"),
            "{kind}: {secret}"
        );
    }
    let near_misses = [
        pem("\n").replace("PRIVATE", "PUBLIC"),
        format!("sk-ant-{}", chars(19)),
        format!("sk-{}", chars(31)),
        format!("ghp_{}", chars(35)),
        format!("github_pat_{}", chars(49)),
        format!("eyJ{}.{}.{}", chars(7), chars(8), chars(8)),
        format!("Bearer {}", chars(15)),
        format!("AKIA{}", upper(15)),
        format!("xoxb-{}", chars(9)),
    ];
    for miss in near_misses {
        let text = format!("x {miss} y");
        assert_eq!(redactor.redact(Surface::Transcript, &text), text);
    }
}

#[test]
fn every_surface_redacts() {
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    let redactor = redactor(&[("sentinel", "OLYMPUS_SENTINEL_a1b2c3d4e5f6")]);
    let input = json!({
        "OLYMPUS_SENTINEL_a1b2c3d4e5f6": [token, {"nested": "OLYMPUS_SENTINEL_a1b2c3d4e5f6"}],
        "count": 3,
        "flag": true,
        "none": null
    });
    let expected = json!({
        "[REDACTED:sentinel]": ["[REDACTED:github_token]", {"nested": "[REDACTED:sentinel]"}],
        "count": 3,
        "flag": true,
        "none": null
    });
    for surface in SURFACES {
        assert_eq!(
            redactor.redact(surface, &format!("OLYMPUS_SENTINEL_a1b2c3d4e5f6 {token}")),
            "[REDACTED:sentinel] [REDACTED:github_token]"
        );
        assert_eq!(redactor.redact_json(surface, &input), expected);
    }
}
