//! The gateway loop: long polling, outbox delivery and the webhook check.

use std::{
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    clock::SharedClock,
    owner_channel::{ChannelChange, ChannelHealth, ChannelReason, DeliveryResult, Reply, SentRef},
};

use super::{BotApi, BotError, OutboxMessage, OwnerChannelApi, Polled, Sleeper, UpdateOutcome};

const CLAIM_LIMIT: i64 = 10;
const LEASE_MS: i64 = 30_000;
const CONFLICT_PAUSE: Duration = Duration::from_secs(30);
const FAILURE_PAUSE: Duration = Duration::from_secs(5);
const DETAIL_CHARS: usize = 200;

#[derive(Debug, Clone, Copy)]
pub struct GatewayConfig {
    pub poll_timeout_s: u64,
    pub outbox_interval: Duration,
    pub webhook_check: Duration,
}

/// What one call of [`Gateway::poll_once`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollOutcome {
    Polled,
    /// A foreign webhook is set.
    Paused,
    Conflict,
    Failed,
}

#[derive(Default)]
struct State {
    /// Absent on the first poll, so that Telegram sends the unconfirmed updates.
    offset: Option<i64>,
    webhook_checked: Option<DateTime<Utc>>,
    webhook_foreign: bool,
    reported_ok: bool,
}

pub struct Gateway {
    bot: Arc<dyn BotApi>,
    api: Arc<dyn OwnerChannelApi>,
    sleeper: Arc<dyn Sleeper>,
    clock: SharedClock,
    config: GatewayConfig,
    state: Mutex<State>,
}

/// The host of a URL, the only part of a foreign webhook that is reported.
fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default();
    host.chars().take(DETAIL_CHARS).collect()
}

impl Gateway {
    pub fn new(
        bot: Arc<dyn BotApi>,
        api: Arc<dyn OwnerChannelApi>,
        sleeper: Arc<dyn Sleeper>,
        clock: SharedClock,
        config: GatewayConfig,
    ) -> Self {
        Self {
            bot,
            api,
            sleeper,
            clock,
            config,
            state: Mutex::new(State::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the API took the state.
    async fn report_state(&self, state: ChannelHealth, reason: Option<ChannelReason>) -> bool {
        self.report_change(ChannelChange {
            state,
            reason,
            detail: None,
        })
        .await
    }

    async fn report_change(&self, change: ChannelChange) -> bool {
        let ok = change.state == ChannelHealth::Ok;
        let result = self.api.set_channel_state(change).await;
        if let Err(error) = &result {
            tracing::warn!(%error, "the channel state was not reported");
        }
        self.state().reported_ok = ok && result.is_ok();
        result.is_ok()
    }

    /// Pauses polling while a webhook is set.
    pub async fn check_webhook(&self) {
        let url = match self.bot.webhook_url().await {
            Ok(url) => url,
            Err(error) => {
                tracing::warn!(%error, "the webhook was not checked");
                return;
            }
        };
        let was_foreign = {
            let mut state = self.state();
            state.webhook_checked = Some(self.clock.now());
            std::mem::replace(&mut state.webhook_foreign, !url.is_empty())
        };
        if !url.is_empty() {
            tracing::error!("a foreign webhook is set, polling is paused");
            self.report_change(ChannelChange {
                state: ChannelHealth::Degraded,
                reason: Some(ChannelReason::ForeignWebhook),
                detail: Some(host(&url)),
            })
            .await;
        } else if was_foreign {
            self.report_state(ChannelHealth::Ok, None).await;
        }
    }

    fn webhook_check_due(&self) -> bool {
        let interval = TimeDelta::from_std(self.config.webhook_check).unwrap_or(TimeDelta::MAX);
        self.state()
            .webhook_checked
            .is_none_or(|at| self.clock.now() - at >= interval)
    }

    /// One `getUpdates` with the handling of its batch.
    pub async fn poll_once(&self) -> PollOutcome {
        if self.webhook_check_due() {
            self.check_webhook().await;
        }
        let (foreign, offset) = {
            let state = self.state();
            (state.webhook_foreign, state.offset)
        };
        if foreign {
            return PollOutcome::Paused;
        }
        let batch = self
            .bot
            .get_updates(offset, self.config.poll_timeout_s)
            .await;
        let updates = match batch {
            Ok(updates) => updates,
            Err(BotError::Conflict) => {
                tracing::error!("a second poller is running");
                let reason = Some(ChannelReason::PollingConflict);
                self.report_state(ChannelHealth::Degraded, reason).await;
                self.sleeper.sleep(CONFLICT_PAUSE).await;
                self.check_webhook().await;
                return PollOutcome::Conflict;
            }
            Err(error) => {
                tracing::warn!(%error, "polling failed");
                let reason = Some(ChannelReason::TelegramUnreachable);
                self.report_state(ChannelHealth::Degraded, reason).await;
                return PollOutcome::Failed;
            }
        };
        if !self.state().reported_ok {
            self.report_state(ChannelHealth::Ok, None).await;
        }
        for update in updates {
            if !self.take(update).await {
                return PollOutcome::Failed;
            }
        }
        PollOutcome::Polled
    }

    /// Confirms an update only after the API answered for it.
    async fn take(&self, update: Polled) -> bool {
        let next = Some(update.update_id + 1);
        let Some(inbound) = update.inbound else {
            self.state().offset = next;
            return true;
        };
        let result = match self.api.post_update(&inbound).await {
            Ok(result) => result,
            Err(error) => {
                tracing::warn!(%error, update_id = update.update_id, "an update was not taken");
                return false;
            }
        };
        self.state().offset = next;
        if result.outcome != UpdateOutcome::Duplicate {
            for reply in &result.replies {
                if let Err(error) = self.execute(reply).await {
                    tracing::warn!(%error, "a reply was not sent");
                }
            }
        }
        true
    }

    /// Returns the message id of a `Send`.
    async fn execute(&self, reply: &Reply) -> Result<Option<(i64, i64)>, BotError> {
        match reply {
            Reply::Send {
                chat_id,
                text,
                buttons,
                ..
            } => {
                let message_id = self.bot.send_message(*chat_id, text, buttons).await?;
                Ok(Some((*chat_id, message_id)))
            }
            Reply::Edit {
                chat_id,
                message_id,
                text,
                buttons,
            } => {
                self.bot
                    .edit_message_text(*chat_id, *message_id, text, buttons)
                    .await?;
                Ok(None)
            }
            Reply::AnswerCallback {
                callback_query_id,
                text,
                show_alert,
            } => {
                self.bot
                    .answer_callback_query(callback_query_id, text.as_deref(), *show_alert)
                    .await?;
                Ok(None)
            }
        }
    }

    async fn deliver(&self, message: &OutboxMessage) -> Result<Vec<SentRef>, BotError> {
        let mut sent = Vec::new();
        for (op_index, op) in (0..).zip(&message.ops) {
            if let Some((chat_id, message_id)) = self.execute(op).await? {
                sent.push(SentRef {
                    op_index,
                    chat_id,
                    message_id,
                });
            }
        }
        Ok(sent)
    }

    /// Claims due rows, sends them and reports each result.
    pub async fn drain_once(&self) {
        let messages = match self.api.claim(CLAIM_LIMIT, LEASE_MS).await {
            Ok(messages) => messages,
            Err(error) => {
                tracing::warn!(%error, "the outbox was not claimed");
                return;
            }
        };
        for message in messages {
            let failed = |error: String| DeliveryResult::Failed { error };
            let result = match self.deliver(&message).await {
                Ok(sent) => DeliveryResult::Delivered { sent },
                Err(BotError::RetryAfter(seconds)) => {
                    self.sleeper.sleep(Duration::from_secs(seconds)).await;
                    DeliveryResult::Retry { retry_after_s: 0 }
                }
                Err(BotError::Forbidden) => DeliveryResult::BlockedByUser,
                Err(BotError::BadRequest) => failed("http_400".to_owned()),
                Err(BotError::Conflict) => failed("http_409".to_owned()),
                Err(BotError::Server(status)) => failed(format!("http_{status}")),
                Err(BotError::Transport) => failed("transport".to_owned()),
            };
            let blocked = result == DeliveryResult::BlockedByUser;
            if let Err(error) = self.api.report(message.outbox_id, result).await {
                tracing::warn!(%error, "a delivery was not reported");
            }
            // The other rows would be refused too; their leases run out.
            if blocked {
                return;
            }
        }
    }

    async fn poll_loop(&self) {
        loop {
            match self.poll_once().await {
                PollOutcome::Polled | PollOutcome::Conflict => {}
                PollOutcome::Paused => self.sleeper.sleep(self.config.outbox_interval).await,
                PollOutcome::Failed => self.sleeper.sleep(FAILURE_PAUSE).await,
            }
        }
    }

    async fn drain_loop(&self) {
        loop {
            self.drain_once().await;
            self.sleeper.sleep(self.config.outbox_interval).await;
        }
    }

    /// Polls and drains side by side until `shutdown` resolves, so that an open long poll never
    /// delays a delivery.
    pub async fn run(&self, shutdown: impl Future<Output = ()>) {
        tokio::select! {
            () = shutdown => {}
            () = self.poll_loop() => {}
            () = self.drain_loop() => {}
        }
    }
}
