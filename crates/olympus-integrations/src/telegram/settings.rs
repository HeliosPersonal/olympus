//! Settings of the gateway process. It takes no database setting.

use std::{fmt, ops::RangeInclusive, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::Url;

const TOKEN: &str = "OLYMPUS_TELEGRAM_BOT_TOKEN";
const API_URL: &str = "OLYMPUS_API_URL";
const KEY: &str = "OLYMPUS_OWNER_CHANNEL_KEY";
const API_BASE: &str = "OLYMPUS_TELEGRAM_API_BASE";
const PROXY: &str = "OLYMPUS_TELEGRAM_PROXY_URL";
const POLL_TIMEOUT: &str = "OLYMPUS_GATEWAY_POLL_TIMEOUT_S";
const OUTBOX_INTERVAL: &str = "OLYMPUS_GATEWAY_OUTBOX_INTERVAL_MS";
const WEBHOOK_CHECK: &str = "OLYMPUS_GATEWAY_WEBHOOK_CHECK_S";
const TELEGRAM: &str = "https://api.telegram.org";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TelegramSettingsError {
    #[error("{0} is required")]
    Missing(&'static str),
    #[error("invalid {0}")]
    Invalid(&'static str),
}

#[derive(Clone)]
pub struct TelegramSettings {
    pub(super) bot_token: String,
    pub(super) api_url: String,
    pub(super) owner_channel_key: Vec<u8>,
    pub(super) api_base: String,
    pub(super) proxy_url: Option<String>,
    pub poll_timeout_s: u64,
    pub outbox_interval: Duration,
    pub webhook_check: Duration,
}

impl fmt::Debug for TelegramSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelegramSettings")
            .field("bot_token", &"[REDACTED]")
            .field("owner_channel_key", &"[REDACTED]")
            .field("poll_timeout_s", &self.poll_timeout_s)
            .field("outbox_interval", &self.outbox_interval)
            .field("webhook_check", &self.webhook_check)
            .finish_non_exhaustive()
    }
}

fn valid_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, secret)| {
        (3..=12).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_digit())
            && secret.len() >= 20
            && secret
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

fn web_url(value: &str) -> Option<Url> {
    Url::parse(value)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

impl TelegramSettings {
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, TelegramSettingsError> {
        use TelegramSettingsError::{Invalid, Missing};
        let optional = |name: &str| lookup(name).filter(|value| !value.is_empty());
        let required = |name: &'static str| optional(name).ok_or(Missing(name));
        let number = |name: &'static str, default: u64, range: RangeInclusive<u64>| {
            optional(name).map_or(Ok(default), |raw| {
                raw.parse()
                    .ok()
                    .filter(|value| range.contains(value))
                    .ok_or(Invalid(name))
            })
        };
        let bot_token = required(TOKEN)?;
        if !valid_token(&bot_token) {
            return Err(Invalid(TOKEN));
        }
        let api_url = required(API_URL)?;
        web_url(&api_url).ok_or(Invalid(API_URL))?;
        let owner_channel_key = STANDARD
            .decode(required(KEY)?)
            .ok()
            .filter(|key| key.len() == 32)
            .ok_or(Invalid(KEY))?;
        let api_base = optional(API_BASE).unwrap_or_else(|| TELEGRAM.to_owned());
        let base = web_url(&api_base).ok_or(Invalid(API_BASE))?;
        let telegram = base.scheme() == "https" && base.host_str() == Some("api.telegram.org");
        if !telegram && !loopback(&base) {
            return Err(Invalid(API_BASE));
        }
        let proxy_url = optional(PROXY);
        if proxy_url
            .as_deref()
            .is_some_and(|url| web_url(url).is_none())
        {
            return Err(Invalid(PROXY));
        }
        Ok(Self {
            bot_token,
            api_url: api_url.trim_end_matches('/').to_owned(),
            owner_channel_key,
            api_base: api_base.trim_end_matches('/').to_owned(),
            proxy_url,
            poll_timeout_s: number(POLL_TIMEOUT, 25, 0..=50)?,
            outbox_interval: Duration::from_millis(number(OUTBOX_INTERVAL, 1_000, 200..=10_000)?),
            webhook_check: Duration::from_secs(number(WEBHOOK_CHECK, 300, 30..=3_600)?),
        })
    }
}
