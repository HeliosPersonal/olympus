use jsonwebtoken::jwk::JwkSet;
use olympus_platform::clock::monotonic_now;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Default)]
struct State {
    keys: Option<JwkSet>,
    fetched: Option<Instant>,
    last_attempt: Option<Instant>,
}
#[derive(Default)]
struct Entry {
    state: Mutex<State>,
    refresh: Mutex<()>,
}
static CACHE: OnceLock<Mutex<HashMap<String, Arc<Entry>>>> = OnceLock::new();

/// Why no verification key is available. Callers treat every variant alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum JwksError {
    #[error("the key set is unavailable")]
    Unavailable,
    #[error("the key set has no such key")]
    UnknownKey,
    #[error("the key cannot be used")]
    InvalidKey,
}

pub async fn key(url: &str, kid: &str) -> Result<jsonwebtoken::DecodingKey, JwksError> {
    let entry = {
        let mut map = CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .await;
        map.entry(url.to_owned()).or_default().clone()
    };
    {
        let state = entry.state.lock().await;
        if state
            .fetched
            .is_some_and(|t| t.elapsed() < Duration::from_secs(300))
            && let Some(key) = state.keys.as_ref().and_then(|keys| keys.find(kid))
        {
            return jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| JwksError::InvalidKey);
        }
        if state
            .last_attempt
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return Err(JwksError::Unavailable);
        }
    }
    let _refresh = entry.refresh.lock().await;
    {
        let mut state = entry.state.lock().await;
        if state
            .fetched
            .is_some_and(|t| t.elapsed() < Duration::from_secs(300))
            && let Some(key) = state.keys.as_ref().and_then(|keys| keys.find(kid))
        {
            return jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| JwksError::InvalidKey);
        }
        if state
            .last_attempt
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return Err(JwksError::Unavailable);
        }
        state.last_attempt = Some(monotonic_now());
    }
    let keys = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| JwksError::Unavailable)?
        .get(url)
        .send()
        .await
        .map_err(|_| JwksError::Unavailable)?
        .error_for_status()
        .map_err(|_| JwksError::Unavailable)?
        .json::<JwkSet>()
        .await
        .map_err(|_| JwksError::Unavailable)?;
    let mut state = entry.state.lock().await;
    if keys.find(kid).is_some() {
        state.last_attempt = None;
    }
    state.keys = Some(keys);
    state.fetched = Some(monotonic_now());
    let key = state
        .keys
        .as_ref()
        .and_then(|keys| keys.find(kid))
        .ok_or(JwksError::UnknownKey)?;
    jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| JwksError::InvalidKey)
}
