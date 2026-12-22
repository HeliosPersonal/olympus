//! The token of one agent attempt: signed, short-lived and bound to the attempt and its fencing
//! value.

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::ids::AttemptId;

const KEY_BYTES: usize = 32;

/// The key that signs attempt tokens.
#[derive(Clone)]
pub struct AgentTokenKey(Vec<u8>);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the agent token key is not the base64 of 32 bytes")]
pub struct InvalidTokenKey;

impl AgentTokenKey {
    pub fn from_base64(value: &str) -> Result<Self, InvalidTokenKey> {
        let key = STANDARD.decode(value).map_err(|_| InvalidTokenKey)?;
        if key.len() != KEY_BYTES {
            return Err(InvalidTokenKey);
        }
        Ok(Self(key))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for AgentTokenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AgentTokenKey(..)")
    }
}

pub fn mint_agent_token(
    key: &[u8],
    attempt_id: AttemptId,
    fencing_token: i64,
    expires_at: DateTime<Utc>,
) -> String {
    let prefix = format!("v1.{attempt_id}.{fencing_token}.{}", expires_at.timestamp());
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(prefix.as_bytes());
    format!(
        "{prefix}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

/// The fencing token of a valid token for `path`. One minute of clock skew is accepted.
pub fn verify(key: &[u8], token: &str, path: AttemptId, now: DateTime<Utc>) -> Option<i64> {
    let fields: Vec<_> = token.split('.').collect();
    if fields.len() != 5 || fields[0] != "v1" {
        return None;
    }
    let attempt: AttemptId = fields[1].parse().ok()?;
    let fence: i64 = fields[2].parse().ok()?;
    let expires: i64 = fields[3].parse().ok()?;
    if attempt != path
        || fence < 0
        || expires < now.timestamp() - 60
        || expires > now.timestamp() + 14_400 + 60
    {
        return None;
    }
    let signature = URL_SAFE_NO_PAD.decode(fields[4]).ok()?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).ok()?;
    mac.update(fields[..4].join(".").as_bytes());
    mac.verify_slice(&signature).ok()?;
    Some(fence)
}
