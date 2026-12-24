//! Write-time redaction: known secret values first, then pattern detectors.

mod patterns;

use std::sync::{Arc, PoisonError, RwLock};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use serde_json::{Map, Value};

/// A shorter value would redact ordinary text.
const MIN_SECRET_BYTES: usize = 8;

struct Secret {
    value: String,
    label: String,
    /// The value and its encoded forms.
    forms: Vec<String>,
}

/// The known secret values of a process.
#[derive(Default)]
pub struct SecretRegistry {
    secrets: RwLock<Vec<Secret>>,
}

fn json_escaped(value: &str) -> String {
    let quoted = Value::String(value.to_owned()).to_string();
    quoted[1..quoted.len() - 1].to_owned()
}

/// RFC 3986: everything but the unreserved characters.
fn percent_encoded(value: &str) -> String {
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

fn forms(value: &str) -> Vec<String> {
    let escaped = json_escaped(value);
    let mut forms = vec![
        value.to_owned(),
        // A stream line can hold JSON inside a JSON string.
        json_escaped(&escaped),
        escaped,
        STANDARD.encode(value),
        STANDARD_NO_PAD.encode(value),
        URL_SAFE.encode(value),
        URL_SAFE_NO_PAD.encode(value),
        percent_encoded(value),
    ];
    forms.sort();
    forms.dedup();
    forms
}

impl SecretRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Values under 8 bytes are ignored.
    pub fn register(&self, label: &str, value: &str) {
        if value.len() < MIN_SECRET_BYTES {
            return;
        }
        let mut secrets = self.secrets.write().unwrap_or_else(PoisonError::into_inner);
        if secrets.iter().all(|secret| secret.value != value) {
            secrets.push(Secret {
                value: value.to_owned(),
                label: label.to_owned(),
                forms: forms(value),
            });
        }
    }

    pub fn len(&self) -> usize {
        self.secrets
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether raw bytes, text or not, hold any registered form of a value.
    pub fn found_in(&self, bytes: &[u8]) -> bool {
        let secrets = self.secrets.read().unwrap_or_else(PoisonError::into_inner);
        secrets.iter().flat_map(|secret| &secret.forms).any(|form| {
            bytes
                .windows(form.len())
                .any(|window| window == form.as_bytes())
        })
    }

    /// Replaces every registered form; overlapping matches become one marker, so that no part
    /// of either value survives.
    fn replace(&self, text: &str) -> String {
        let secrets = self.secrets.read().unwrap_or_else(PoisonError::into_inner);
        let mut found: Vec<(usize, usize, &str)> = Vec::new();
        for secret in secrets.iter() {
            for form in &secret.forms {
                found.extend(
                    text.match_indices(form.as_str())
                        .map(|(at, part)| (at, at + part.len(), secret.label.as_str())),
                );
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
        let mut merged: Vec<(usize, usize, &str)> = Vec::new();
        for (start, end, label) in found {
            match merged.last_mut() {
                Some(last) if start < last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end, label)),
            }
        }
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        for (start, end, label) in merged {
            out.push_str(&text[copied..start]);
            out.push_str(&format!("[REDACTED:{label}]"));
            copied = end;
        }
        out.push_str(&text[copied..]);
        out
    }
}

/// Where redacted text goes. Every surface redacts alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Transcript,
    Span,
    PullRequestBody,
    OutboxMessage,
}

#[derive(Clone, Default)]
pub struct Redactor {
    pub registry: Arc<SecretRegistry>,
}

impl Redactor {
    pub fn redact(&self, _surface: Surface, text: &str) -> String {
        patterns::redact(self.registry.replace(text))
    }

    /// Covers every string and every key.
    pub fn redact_json(&self, surface: Surface, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.redact(surface, text)),
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|item| self.redact_json(surface, item))
                    .collect(),
            ),
            Value::Object(object) => Value::Object(
                object
                    .iter()
                    .map(|(key, item)| (self.redact(surface, key), self.redact_json(surface, item)))
                    .collect::<Map<_, _>>(),
            ),
            other => other.clone(),
        }
    }
}
