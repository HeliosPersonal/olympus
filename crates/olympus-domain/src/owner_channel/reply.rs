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

    /// Prefixes `origin` to every link button that is a path.
    #[must_use]
    pub fn with_origin(mut self, origin: &str) -> Reply {
        for button in self.buttons_mut().into_iter().flatten().flatten() {
            if let ReplyButton::Url { url, .. } = button
                && url.starts_with('/')
            {
                url.insert_str(0, origin);
            }
        }
        self
    }

    /// Drops the link buttons, for a server without a public origin.
    #[must_use]
    pub fn without_links(mut self) -> Reply {
        if let Some(rows) = self.buttons_mut() {
            for row in rows.iter_mut() {
                row.retain(|button| !matches!(button, ReplyButton::Url { .. }));
            }
            rows.retain(|row| !row.is_empty());
        }
        self
    }

    fn buttons_mut(&mut self) -> Option<&mut Vec<Vec<ReplyButton>>> {
        match self {
            Reply::Send { buttons, .. } | Reply::Edit { buttons, .. } => Some(buttons),
            Reply::AnswerCallback { .. } => None,
        }
    }
}
