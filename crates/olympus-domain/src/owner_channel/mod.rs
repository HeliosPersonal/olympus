//! The owner channel: the Telegram binding, the normalized updates and the replies.

mod binding;
mod inbound;
mod notice;
mod notice_text;
mod reply;
mod text;
pub mod token;

pub use binding::{
    BindingId, BindingState, BindingView, ChannelState, LINK_CODE_TTL_SECS, RevokeSource,
    link_code, link_code_hash, telegram_name,
};
pub use inbound::{Command, InboundKind, InboundUpdate, classify};
pub use notice::{
    ChannelChange, ChannelHealth, ChannelReason, DeliveryResult, Notice, NoticeKind, OutboxId,
    SentRef,
};
pub use notice_text::{plain, render_notice};
pub use reply::{Reply, ReplyButton};
pub use text::{Locale, Msg, render};
