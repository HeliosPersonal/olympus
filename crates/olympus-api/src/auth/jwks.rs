use jsonwebtoken::jwk::JwkSet;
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

pub async fn key(url: &str, kid: &str) -> Result<jsonwebtoken::DecodingKey, ()> {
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
            return jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| ());
        }
        if state
            .last_attempt
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return Err(());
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
            return jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| ());
        }
        if state
            .last_attempt
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return Err(());
        }
        state.last_attempt = Some(Instant::now());
    }
    let keys = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| ())?
        .get(url)
        .send()
        .await
        .map_err(|_| ())?
        .error_for_status()
        .map_err(|_| ())?
        .json::<JwkSet>()
        .await
        .map_err(|_| ())?;
    let mut state = entry.state.lock().await;
    if keys.find(kid).is_some() {
        state.last_attempt = None;
    }
    state.keys = Some(keys);
    state.fetched = Some(Instant::now());
    let key = state
        .keys
        .as_ref()
        .and_then(|keys| keys.find(kid))
        .ok_or(())?;
    jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| ())
}
