//! The binding of the owner's Telegram identity and its single-use link code.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// A link code is valid while `now < expires_at`.
pub const LINK_CODE_TTL_SECS: i64 = 600;

const NAME_MAX_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct BindingId(pub Uuid);

impl std::fmt::Display for BindingId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingState {
    Pending,
    Active,
    Revoked,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BindingView {
    pub id: BindingId,
    pub state: BindingState,
    pub telegram_user_id: i64,
    pub telegram_name: String,
    pub created_at: DateTime<Utc>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ChannelState {
    pub state: String,
    pub reason: Option<String>,
    pub updated_at: DateTime<Utc>,
}

/// Where a revocation came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevokeSource {
    Portal,
    Telegram { update_id: i64 },
}

/// The code of 16 random bytes: 22 characters of unpadded base64url.
pub fn link_code(bytes: [u8; 16]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Only this hash of a code is stored.
pub fn link_code_hash(code: &str) -> [u8; 32] {
    Sha256::digest(code.as_bytes()).into()
}

/// The stored name of a Telegram account: no control characters, at most 100 characters.
pub fn telegram_name(display_name: &str) -> String {
    let name: String = display_name
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX_CHARS)
        .collect();
    if name.is_empty() {
        "Telegram user".to_owned()
    } else {
        name
    }
}
