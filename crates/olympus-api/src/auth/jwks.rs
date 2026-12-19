use jsonwebtoken::jwk::JwkSet;
use std::{
    collections::HashMap,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
struct Cached {
    keys: JwkSet,
    fetched: Instant,
    unknown_refresh: Option<Instant>,
}
static CACHE: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
pub async fn key(url: &str, kid: &str) -> Result<jsonwebtoken::DecodingKey, ()> {
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .await;
    let now = Instant::now();
    let fetch = match cache.get(url) {
        None => true,
        Some(entry) if now.duration_since(entry.fetched) >= Duration::from_secs(300) => true,
        Some(entry) if entry.keys.find(kid).is_none() => entry
            .unknown_refresh
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)),
        Some(_) => false,
    };
    if fetch {
        let unknown = cache
            .get(url)
            .is_some_and(|entry| entry.keys.find(kid).is_none());
        let response = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| ())?
            .get(url)
            .send()
            .await
            .map_err(|_| ())?
            .error_for_status()
            .map_err(|_| ())?;
        let keys = response.json::<JwkSet>().await.map_err(|_| ())?;
        let last = if unknown {
            Some(now)
        } else {
            cache.get(url).and_then(|entry| entry.unknown_refresh)
        };
        cache.insert(
            url.to_owned(),
            Cached {
                keys,
                fetched: now,
                unknown_refresh: last,
            },
        );
    }
    let key = cache
        .get(url)
        .and_then(|entry| entry.keys.find(kid))
        .ok_or(())?;
    jsonwebtoken::DecodingKey::from_jwk(key).map_err(|_| ())
}
