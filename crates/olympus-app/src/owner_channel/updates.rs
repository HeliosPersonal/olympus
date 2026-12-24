//! Resolves the sender of an update and handles it.

use std::sync::Arc;

use olympus_domain::{
    domain::actor::Actor,
    ids::MemberId,
    owner_channel::{
        BindingId, BindingState, Command, InboundUpdate, Locale, Msg, Reply, RevokeSource,
        classify, link_code_hash, render, telegram_name,
    },
};

use super::{BindingError, CommandDispatcher, Redeem, TelegramBinding};

const PRIVATE_CHAT: &str = "private";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    Owner {
        member_id: MemberId,
        binding_id: BindingId,
    },
    Pending {
        binding_id: BindingId,
    },
    Unknown,
}

#[derive(Debug)]
pub enum InboundOutcome {
    /// No reply and no state change.
    Ignored,
    Handled(Vec<Reply>),
}

pub struct UpdateHandler {
    pub binding: Arc<dyn TelegramBinding>,
    pub commands: Arc<dyn CommandDispatcher>,
}

impl UpdateHandler {
    /// Reads the store on every call, so a revocation applies from the next update.
    pub async fn resolve_sender(&self, u: &InboundUpdate) -> Result<Sender, BindingError> {
        if u.chat_type != PRIVATE_CHAT {
            return Ok(Sender::Unknown);
        }
        let live = self.binding.live_binding(u.from_user_id, u.chat_id).await?;
        Ok(match live {
            Some(live) if live.member_is_active_owner => match live.state {
                BindingState::Pending => Sender::Pending {
                    binding_id: live.id,
                },
                BindingState::Active => Sender::Owner {
                    member_id: live.member_id,
                    binding_id: live.id,
                },
                BindingState::Revoked => Sender::Unknown,
            },
            _ => Sender::Unknown,
        })
    }

    pub async fn handle_update(&self, u: &InboundUpdate) -> Result<InboundOutcome, BindingError> {
        let reply = |msg: Msg| {
            InboundOutcome::Handled(vec![Reply::send(u.chat_id, render(&msg, Locale::En))])
        };
        Ok(match (self.resolve_sender(u).await?, classify(u)) {
            (Sender::Unknown, Command::Start(code)) if u.chat_type == PRIVATE_CHAT => {
                let redeem = Redeem {
                    code_hash: link_code_hash(&code),
                    telegram_user_id: u.from_user_id,
                    chat_id: u.chat_id,
                    telegram_name: telegram_name(&u.display_name),
                    update_id: u.update_id,
                };
                if self.binding.redeem(&redeem).await? {
                    reply(Msg::BindingRequested)
                } else {
                    reply(Msg::CodeInvalid)
                }
            }
            (Sender::Unknown, _) => {
                tracing::debug!(
                    update_id = u.update_id,
                    reason = "unknown_sender",
                    "update ignored"
                );
                InboundOutcome::Ignored
            }
            (
                Sender::Pending { binding_id } | Sender::Owner { binding_id, .. },
                Command::Unlink,
            ) => {
                self.unlink(binding_id, u.update_id).await?;
                reply(Msg::Unlinked)
            }
            (Sender::Pending { .. }, Command::Start(_)) => reply(Msg::AlreadyBound),
            (Sender::Pending { .. }, Command::Other) => reply(Msg::PendingConfirmation),
            (Sender::Owner { member_id, .. }, _) => {
                InboundOutcome::Handled(self.commands.dispatch(member_id, u).await?)
            }
        })
    }

    async fn unlink(&self, id: BindingId, update_id: i64) -> Result<(), BindingError> {
        let actor = Actor::Machine("owner-channel".to_owned());
        let source = RevokeSource::Telegram { update_id };
        match self.binding.revoke(&actor, id, source).await {
            // Revoked in the portal since the sender was resolved.
            Ok(_) | Err(BindingError::AlreadyRevoked) => Ok(()),
            Err(error) => Err(error),
        }
    }
}
