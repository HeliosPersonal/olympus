//! The gateway loop: long polling, outbox delivery and the webhook check.

use std::{
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    clock::SharedClock,
    owner_channel::{ChannelChange, ChannelHealth, ChannelReason},
};
use tokio::sync::watch;

use super::{
    BotApi, BotError, OwnerChannelApi, Polled, Sleeper, UpdateOutcome, gateway_delivery::stopped,
};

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
    /// Telegram asked to wait, which was done.
    RateLimited,
    Stopped,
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
    pub(super) bot: Arc<dyn BotApi>,
    pub(super) api: Arc<dyn OwnerChannelApi>,
    pub(super) sleeper: Arc<dyn Sleeper>,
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
    pub(super) async fn report_state(
        &self,
        state: ChannelHealth,
        reason: Option<ChannelReason>,
    ) -> bool {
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
        let (_running, stop) = watch::channel(false);
        self.poll_until(&stop).await
    }

    /// A stop request cancels the waiting, never the handling of an update.
    async fn poll_until(&self, stop: &watch::Receiver<bool>) -> PollOutcome {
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
        let batch = tokio::select! {
            batch = self.bot.get_updates(offset, self.config.poll_timeout_s) => batch,
            () = stopped(stop) => return PollOutcome::Stopped,
        };
        let updates = match batch {
            Ok(updates) => updates,
            Err(BotError::Conflict) => {
                tracing::error!("a second poller is running");
                let reason = Some(ChannelReason::PollingConflict);
                self.report_state(ChannelHealth::Degraded, reason).await;
                if !self.pause(CONFLICT_PAUSE, stop).await {
                    return PollOutcome::Stopped;
                }
                self.check_webhook().await;
                return PollOutcome::Conflict;
            }
            Err(BotError::RetryAfter(seconds)) => {
                self.pause(Duration::from_secs(seconds), stop).await;
                return PollOutcome::RateLimited;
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
            if *stop.borrow() {
                return PollOutcome::Stopped;
            }
            if !self.take(update, stop).await {
                return PollOutcome::Failed;
            }
        }
        PollOutcome::Polled
    }

    /// Confirms an update only after the API answered for it.
    async fn take(&self, update: Polled, stop: &watch::Receiver<bool>) -> bool {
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
            self.send_replies(&result.replies, stop).await;
        }
        true
    }

    async fn poll_loop(&self, stop: &watch::Receiver<bool>) {
        while !*stop.borrow() {
            match self.poll_until(stop).await {
                PollOutcome::Paused => self.pause(self.config.outbox_interval, stop).await,
                PollOutcome::Failed => self.pause(FAILURE_PAUSE, stop).await,
                PollOutcome::Polled
                | PollOutcome::Conflict
                | PollOutcome::RateLimited
                | PollOutcome::Stopped => true,
            };
        }
    }

    async fn drain_loop(&self, stop: &watch::Receiver<bool>) {
        while !*stop.borrow() {
            self.drain_until(stop).await;
            self.pause(self.config.outbox_interval, stop).await;
        }
    }

    /// Polls and drains side by side until `shutdown` resolves, so that an open long poll never
    /// delays a delivery. A message that is being sent is sent and reported first.
    pub async fn run(&self, shutdown: impl Future<Output = ()>) {
        let (stopping, stop) = watch::channel(false);
        let signal = async {
            shutdown.await;
            stopping.send_replace(true);
        };
        tokio::join!(signal, self.poll_loop(&stop), self.drain_loop(&stop));
    }
}
