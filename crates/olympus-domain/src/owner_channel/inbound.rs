//! The normalized update the gateway sends.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboundKind {
    Message,
    CallbackQuery,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct InboundUpdate {
    pub update_id: i64,
    pub kind: InboundKind,
    pub from_user_id: i64,
    pub chat_id: i64,
    pub chat_type: String,
    pub text: Option<String>,
    pub display_name: String,
    pub callback_data: Option<String>,
    pub callback_query_id: Option<String>,
    pub message_id: Option<i64>,
    pub reply_to_message_id: Option<i64>,
    pub date: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `/start` with a 22-character link code.
    Start(String),
    Unlink,
    Other,
}

/// The command of a message; a callback is always `Other`.
pub fn classify(update: &InboundUpdate) -> Command {
    let (InboundKind::Message, Some(text)) = (update.kind, update.text.as_deref()) else {
        return Command::Other;
    };
    let text = text.trim();
    let (head, argument) = match text.split_once(' ') {
        Some((head, argument)) => (head, Some(argument)),
        None => (text, None),
    };
    let name = match head.split_once('@') {
        Some((name, bot))
            if !bot.is_empty() && bot.chars().all(|c| c.is_alphanumeric() || c == '_') =>
        {
            name
        }
        _ => head,
    };
    match (name, argument) {
        ("/start", Some(code)) if is_link_code(code) => Command::Start(code.to_owned()),
        ("/unlink", None) => Command::Unlink,
        _ => Command::Other,
    }
}

fn is_link_code(code: &str) -> bool {
    code.len() == 22
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
