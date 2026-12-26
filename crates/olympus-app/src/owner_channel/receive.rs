//! Takes one update of the gateway, once.

use olympus_domain::owner_channel::InboundUpdate;

use super::{
    BindingError, InboundOutcome, OutboxError, OwnerOutbox, Sender, UpdateHandler, UpdateOutcome,
    UpdateResult,
};

#[derive(Debug, thiserror::Error)]
pub enum ReceiveError {
    #[error(transparent)]
    Binding(#[from] BindingError),
    #[error(transparent)]
    Outbox(#[from] OutboxError),
}

/// Handles an update unless it was handled before.
pub async fn receive(
    handler: &UpdateHandler,
    outbox: &dyn OwnerOutbox,
    update: &InboundUpdate,
) -> Result<UpdateResult, ReceiveError> {
    let result = |outcome, replies| UpdateResult {
        update_id: update.update_id,
        outcome,
        replies,
    };
    if outbox.seen_update(update.update_id).await? {
        return Ok(result(UpdateOutcome::Duplicate, Vec::new()));
    }
    // Resolved before the command runs, which may revoke the binding.
    let sender = handler.resolve_sender(update).await?;
    match handler.handle_update(update).await? {
        InboundOutcome::Ignored => Ok(result(UpdateOutcome::Ignored, Vec::new())),
        InboundOutcome::Handled(replies) => {
            if matches!(sender, Sender::Owner { .. }) {
                outbox.owner_reachable().await?;
            }
            outbox.record_update(update.update_id).await?;
            Ok(result(UpdateOutcome::Handled, replies))
        }
    }
}
