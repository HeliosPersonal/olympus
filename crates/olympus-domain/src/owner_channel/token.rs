//! The short-lived token of the owner-channel gateway, `oc1.<expires_unix>.<signature>`.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

pub const OWNER_CHANNEL_TOKEN_MAX_LIFETIME_SECS: i64 = 300;
const LEEWAY_SECS: i64 = 60;

pub fn mint_owner_channel_token(key: &[u8], expires_at: DateTime<Utc>) -> String {
    let prefix = format!("oc1.{}", expires_at.timestamp());
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(prefix.as_bytes());
    format!(
        "{prefix}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    )
}

/// Whether the signature holds, compared in constant time, and the token is neither expired nor
/// longer-lived than allowed.
pub fn verify_owner_channel_token(key: &[u8], token: &str, now: DateTime<Utc>) -> bool {
    let Some((prefix, signature)) = token.rsplit_once('.') else {
        return false;
    };
    let Some(expires) = prefix
        .strip_prefix("oc1.")
        .and_then(|value| value.parse::<i64>().ok())
    else {
        return false;
    };
    let now = now.timestamp();
    if expires <= now || expires > now + OWNER_CHANNEL_TOKEN_MAX_LIFETIME_SECS + LEEWAY_SECS {
        return false;
    }
    let (Ok(signature), Ok(mut mac)) = (
        URL_SAFE_NO_PAD.decode(signature),
        Hmac::<Sha256>::new_from_slice(key),
    ) else {
        return false;
    };
    mac.update(prefix.as_bytes());
    mac.verify_slice(&signature).is_ok()
}
