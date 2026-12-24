//! Parsing of bot commands.

use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;

const ARGS_CHARS: usize = 200;

static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)^/([A-Za-z_]{1,32})(?:@\w+)?(?:\s+(.*))?$").expect("a valid pattern")
});
static TASK_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^t-[0-9]{1,9}$").expect("a valid pattern"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommand {
    /// Lowercase, without the slash.
    pub name: String,
    /// Trimmed, at most 200 characters.
    pub args: String,
}

pub fn parse_command(text: &str) -> Option<ParsedCommand> {
    let found = COMMAND.captures(text.trim())?;
    let args = found.get(2).map_or("", |args| args.as_str().trim());
    Some(ParsedCommand {
        name: found[1].to_lowercase(),
        args: args.chars().take(ARGS_CHARS).collect(),
    })
}

/// Whether the command (lowercase, without the slash) asks for something only the portal does.
pub fn portal_only_word(name: &str) -> bool {
    matches!(
        name,
        "accept"
            | "reject"
            | "new"
            | "failover"
            | "budget"
            | "config"
            | "settings"
            | "secret"
            | "secrets"
            | "member"
            | "members"
            | "policy"
            | "policies"
            | "workflow"
            | "workflows"
            | "profile"
            | "profiles"
            | "integration"
            | "integrations"
            | "environment"
    )
}

/// The task key the argument names, uppercased.
pub fn task_key(args: &str) -> Option<String> {
    TASK_KEY.is_match(args).then(|| args.to_uppercase())
}

/// How long ago `since` was.
pub fn age(since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let seconds = (now - since).num_seconds();
    let minutes = seconds / 60;
    match seconds {
        ..60 => "now".to_owned(),
        60..3_600 => format!("{minutes}m"),
        3_600..86_400 => format!("{}h {}m", minutes / 60, minutes % 60),
        _ => format!("{}d", seconds / 86_400),
    }
}
