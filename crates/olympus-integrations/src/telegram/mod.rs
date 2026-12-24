//! The adapters of the gateway process: the Telegram Bot API and the Olympus API.

mod api;
mod bot;
mod settings;

pub use api::HttpOwnerChannelApi;
pub use bot::HttpBotApi;
pub use settings::{TelegramSettings, TelegramSettingsError};

use std::time::Duration;

use reqwest::{Client, ClientBuilder, redirect::Policy};

/// A client that follows no redirect, which could take a credential elsewhere.
fn client() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .user_agent("olympus")
}
