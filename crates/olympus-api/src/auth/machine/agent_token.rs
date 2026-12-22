use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use olympus_domain::ids::AttemptId;
use sha2::Sha256;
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
