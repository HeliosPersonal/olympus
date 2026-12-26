//! Use cases of the owner channel.

mod callbacks;
mod commands;
mod control;
mod control_ports;
mod dispatch;
mod gateway;
mod gateway_delivery;
mod gateway_ports;
mod outbox;
mod ports;
mod receive;
mod updates;

pub use commands::OwnerCommands;
pub use control::OwnerControl;
pub use control_ports::{
    ActionTokens, ActivePause, AuditEntry, ControlError, NewAction, OwnerPreferences, OwnerStore,
    PrefError, RedeemedAction, RunControl, RunUsage, TokenError,
};
pub use dispatch::{CommandDispatcher, UnknownCommands};
pub use gateway::{Gateway, GatewayConfig, PollOutcome};
pub use gateway_ports::{
    BotApi, BotError, OutboxMessage, OwnerChannelApi, OwnerChannelError, Polled, Sleeper,
    TokioSleeper, UpdateOutcome, UpdateResult,
};
pub use outbox::{Claimed, OutboxError, OutboxProjector, OwnerOutbox};
pub use ports::{BindingError, LiveBinding, Redeem, TelegramBinding};
pub use receive::{ReceiveError, receive};
pub use updates::{InboundOutcome, Sender, UpdateHandler};
