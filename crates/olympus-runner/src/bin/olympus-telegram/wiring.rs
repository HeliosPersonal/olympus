//! Composition root of the gateway: the only module that names adapters.

use std::sync::Arc;

use olympus_app::owner_channel::{Gateway, GatewayConfig, TokioSleeper};
use olympus_domain::clock::SharedClock;
use olympus_integrations::telegram::{
    HttpBotApi, HttpOwnerChannelApi, TelegramSettings, TelegramSettingsError,
};
use olympus_platform::clock::SystemClock;

#[derive(Debug, thiserror::Error)]
pub(crate) enum WiringError {
    #[error(transparent)]
    Settings(#[from] TelegramSettingsError),
    /// The cause may hold a URL with a credential, so it is not kept.
    #[error("an HTTP client cannot be built")]
    Client,
}

pub(crate) fn gateway(lookup: &dyn Fn(&str) -> Option<String>) -> Result<Gateway, WiringError> {
    let settings = TelegramSettings::from_lookup(lookup)?;
    let clock: SharedClock = Arc::new(SystemClock);
    let bot = HttpBotApi::new(&settings).map_err(|_| WiringError::Client)?;
    let api =
        HttpOwnerChannelApi::new(&settings, clock.clone()).map_err(|_| WiringError::Client)?;
    let config = GatewayConfig {
        poll_timeout_s: settings.poll_timeout_s,
        outbox_interval: settings.outbox_interval,
        webhook_check: settings.webhook_check,
    };
    Ok(Gateway::new(
        Arc::new(bot),
        Arc::new(api),
        Arc::new(TokioSleeper),
        clock,
        config,
    ))
}
