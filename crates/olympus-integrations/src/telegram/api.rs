//! The gateway's four Olympus API routes, each call with a fresh short-lived token.

use std::time::Duration;

use async_trait::async_trait;
use chrono::TimeDelta;
use olympus_app::owner_channel::{OutboxMessage, OwnerChannelApi, OwnerChannelError, UpdateResult};
use olympus_domain::{
    clock::SharedClock,
    owner_channel::{
        ChannelChange, DeliveryResult, InboundUpdate, OutboxId, token::mint_owner_channel_token,
    },
};
use reqwest::{Client, Response};
use serde_json::{Value, json};

use super::TelegramSettings;

const TOKEN_LIFETIME_SECS: i64 = 60;
const LIMIT: Duration = Duration::from_secs(30);

pub struct HttpOwnerChannelApi {
    http: Client,
    base: String,
    key: Vec<u8>,
    clock: SharedClock,
}

impl HttpOwnerChannelApi {
    pub fn new(settings: &TelegramSettings, clock: SharedClock) -> Result<Self, reqwest::Error> {
        Ok(Self {
            http: super::client().timeout(LIMIT).build()?,
            base: format!("{}/api/v1/owner-channel", settings.api_url),
            key: settings.owner_channel_key.clone(),
            clock,
        })
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Response, OwnerChannelError> {
        let expires = self.clock.now() + TimeDelta::seconds(TOKEN_LIFETIME_SECS);
        let response = self
            .http
            .post(format!("{}{path}", self.base))
            .bearer_auth(mint_owner_channel_token(&self.key, expires))
            .json(body)
            .send()
            .await
            .map_err(|_| OwnerChannelError::Transport)?;
        let status = response.status();
        if !status.is_success() {
            return Err(OwnerChannelError::Status(status.as_u16()));
        }
        Ok(response)
    }

    async fn answer(&self, path: &str, body: &Value) -> Result<Value, OwnerChannelError> {
        self.post(path, body)
            .await?
            .json()
            .await
            .map_err(|_| OwnerChannelError::Unreadable)
    }
}

fn unreadable(_: serde_json::Error) -> OwnerChannelError {
    OwnerChannelError::Unreadable
}

#[async_trait]
impl OwnerChannelApi for HttpOwnerChannelApi {
    async fn post_update(&self, update: &InboundUpdate) -> Result<UpdateResult, OwnerChannelError> {
        let body = serde_json::to_value(update).map_err(unreadable)?;
        let answer = self.answer("/updates", &body).await?;
        serde_json::from_value(answer).map_err(unreadable)
    }

    async fn claim(
        &self,
        limit: i64,
        lease_ms: i64,
    ) -> Result<Vec<OutboxMessage>, OwnerChannelError> {
        let body = json!({ "limit": limit, "lease_ms": lease_ms });
        let mut answer = self.answer("/outbox/claim", &body).await?;
        serde_json::from_value(answer["messages"].take()).map_err(unreadable)
    }

    async fn report(&self, id: OutboxId, result: DeliveryResult) -> Result<(), OwnerChannelError> {
        let body = serde_json::to_value(result).map_err(unreadable)?;
        self.post(&format!("/outbox/{}/result", id.0), &body)
            .await?;
        Ok(())
    }

    async fn set_channel_state(&self, change: ChannelChange) -> Result<bool, OwnerChannelError> {
        let body = serde_json::to_value(change).map_err(unreadable)?;
        let answer = self.answer("/channel-state", &body).await?;
        answer["changed"]
            .as_bool()
            .ok_or(OwnerChannelError::Unreadable)
    }
}
