//! What the gateway sends: the claimed outbox rows and the replies to commands.

use std::time::Duration;

use olympus_domain::owner_channel::{ChannelHealth, ChannelReason, DeliveryResult, Reply, SentRef};
use tokio::sync::watch;

use super::{BotError, Gateway, OutboxMessage};

const CLAIM_LIMIT: i64 = 10;
const LEASE_MS: i64 = 30_000;
const REPLY_ATTEMPTS: u32 = 3;

/// Resolves once a stop is requested.
pub(super) async fn stopped(stop: &watch::Receiver<bool>) {
    // A closed channel means that nothing runs any more.
    stop.clone().wait_for(|stop| *stop).await.ok();
}

impl Gateway {
    /// Whether the whole duration passed without a stop request.
    pub(super) async fn pause(&self, duration: Duration, stop: &watch::Receiver<bool>) -> bool {
        tokio::select! {
            () = self.sleeper.sleep(duration) => true,
            () = stopped(stop) => false,
        }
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

    /// Sends the replies to a command, which are kept nowhere else.
    pub(super) async fn send_replies(&self, replies: &[Reply], stop: &watch::Receiver<bool>) {
        for reply in replies {
            let mut attempts = 1;
            loop {
                match self.execute(reply).await {
                    Ok(_) => break,
                    Err(BotError::RetryAfter(seconds)) if attempts < REPLY_ATTEMPTS => {
                        attempts += 1;
                        if !self.pause(Duration::from_secs(seconds), stop).await {
                            return;
                        }
                    }
                    Err(BotError::Forbidden) => {
                        let reason = Some(ChannelReason::BlockedByUser);
                        self.report_state(ChannelHealth::Unavailable, reason).await;
                        return;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "a reply was not sent");
                        break;
                    }
                }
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
        let (_running, stop) = watch::channel(false);
        self.drain_until(&stop).await;
    }

    /// After a stop request no further row is started; its lease runs out.
    pub(super) async fn drain_until(&self, stop: &watch::Receiver<bool>) {
        let messages = match self.api.claim(CLAIM_LIMIT, LEASE_MS).await {
            Ok(messages) => messages,
            Err(error) => {
                tracing::warn!(%error, "the outbox was not claimed");
                return;
            }
        };
        for message in messages {
            if *stop.borrow() {
                return;
            }
            let failed = |error: String| DeliveryResult::Failed { error };
            let result = match self.deliver(&message).await {
                Ok(sent) => DeliveryResult::Delivered { sent },
                Err(BotError::RetryAfter(seconds)) => {
                    let waited = self.pause(Duration::from_secs(seconds), stop).await;
                    DeliveryResult::Retry {
                        retry_after_s: if waited { 0 } else { seconds },
                    }
                }
                Err(BotError::Forbidden) => DeliveryResult::BlockedByUser,
                Err(BotError::BadRequest | BotError::NotModified) => failed("http_400".to_owned()),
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
}
