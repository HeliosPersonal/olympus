//! The response protocol of the gateway.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Reply {
    Send {
        chat_id: i64,
        text: String,
        buttons: Vec<Vec<ReplyButton>>,
        /// `high` or `low`.
        priority: Option<String>,
    },
    Edit {
        chat_id: i64,
        message_id: i64,
        text: String,
        buttons: Vec<Vec<ReplyButton>>,
    },
    AnswerCallback {
        callback_query_id: String,
        text: Option<String>,
        show_alert: bool,
    },
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplyButton {
    /// `data` is at most 64 bytes.
    Callback { text: String, data: String },
    /// `url` is https only.
    Url { text: String, url: String },
}

impl Reply {
    /// A plain message without buttons.
    pub fn send(chat_id: i64, text: String) -> Reply {
        Reply::Send {
            chat_id,
            text,
            buttons: Vec::new(),
            priority: None,
        }
    }
}
