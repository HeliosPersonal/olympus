//! Login, session and owner-claim routes.

use axum::http::HeaderMap;
use sha2::{Digest, Sha256};

mod callback;
mod login;
mod session;

pub use callback::callback;
pub use login::login;
pub use session::{claim_owner, logout, session};

fn token(headers: &HeaderMap) -> Option<Vec<u8>> {
    let cookie = headers.get("cookie")?.to_str().ok()?;
    let value = cookie
        .split(';')
        .filter_map(|s| s.trim().split_once('='))
        .find(|(k, _)| *k == "olympus_session")?
        .1;
    Some(Sha256::digest(value.as_bytes()).to_vec())
}
