//! Read and risk-reducing bot commands, reminders, digest and preferences
//! (owner-channel T4, AC-04).
//!
//! Choices the card leaves open, fixed by these cases: callback data is the bare token, the
//! audited command name has no slash, digest pages count from 1.

#[path = "telegram_commands/support.rs"]
mod support;

#[path = "telegram_commands/control.rs"]
mod control;
#[path = "telegram_commands/notices.rs"]
mod notices;
#[path = "telegram_commands/reads.rs"]
mod reads;
#[path = "telegram_commands/tokens.rs"]
mod tokens;
