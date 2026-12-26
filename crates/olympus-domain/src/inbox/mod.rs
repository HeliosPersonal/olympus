//! The decision inbox: pending decisions derived from execution state, and what each one permits.

mod model;

pub use model::{InboxAction, InboxItem, InboxKind, UnknownInboxKind, actions_for, deep_link};
