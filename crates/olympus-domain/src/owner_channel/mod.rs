//! The owner channel: the Telegram binding, the normalized updates and the replies.

mod binding;
mod command;
mod command_text;
mod control;
mod digest_text;
mod inbound;
mod labels;
mod notice;
mod notice_text;
mod preferences;
mod production;
mod reply;
mod text;
pub mod token;

pub use binding::{
    BindingId, BindingState, BindingView, ChannelState, LINK_CODE_TTL_SECS, RevokeSource,
    link_code, link_code_hash, telegram_name,
};
pub use command::{ParsedCommand, age, parse_command, portal_only_word, task_key};
pub use command_text::{
    CommandReply, InboxLine, ParkedLine, RunLine, TaskLine, UsageLine, render_command,
};
pub use control::{
    ACTION_TTL_SECS, BotActionKind, CONFIRM_TTL_SECS, PauseAllOutcome, PauseOutcome,
    ResumeAllOutcome, ResumeOutcome, RetryOutcome, RunChange, SteeringEvent, Target,
    has_run_buttons, run_button_kinds,
};
pub use inbound::{Command, InboundKind, InboundUpdate, classify};
pub use notice::{
    ChannelChange, ChannelHealth, ChannelReason, DeliveryResult, DigestPage, Notice, NoticeKind,
    OutboxId, SentRef,
};
pub use notice_text::{plain, render_notice};
pub use preferences::{Preferences, in_quiet_hours, latest_reminder, reminder_due};
pub use production::{ProductionFacts, render_production, short_digest};
pub use reply::{Reply, ReplyButton};
pub use text::{Locale, Msg, render};
