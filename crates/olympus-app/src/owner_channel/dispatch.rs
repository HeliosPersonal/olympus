//! Dispatch of the active owner's commands.

use async_trait::async_trait;
use olympus_domain::{
    ids::MemberId,
    owner_channel::{InboundKind, InboundUpdate, Locale, Msg, Reply, render},
};

use super::BindingError;

#[async_trait]
pub trait CommandDispatcher: Send + Sync {
    async fn dispatch(
        &self,
        member: MemberId,
        update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError>;
}

/// The dispatcher until commands exist: every update is unknown.
pub struct UnknownCommands;

#[async_trait]
impl CommandDispatcher for UnknownCommands {
    async fn dispatch(
        &self,
        _member: MemberId,
        update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError> {
        Ok(match update.kind {
            InboundKind::Message => vec![Reply::send(
                update.chat_id,
                render(&Msg::UnknownCommand, Locale::En),
            )],
            InboundKind::CallbackQuery => update
                .callback_query_id
                .iter()
                .map(|id| Reply::AnswerCallback {
                    callback_query_id: id.clone(),
                    text: None,
                    show_alert: false,
                })
                .collect(),
        })
    }
}
