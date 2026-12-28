//! Free-text intake: text limits, the analyst packet, patch merging and the intake status.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Brief, invalid_brief_fields, is_valid_title};

pub const ANALYST_SCHEMA_VERSION: u16 = 1;

/// An enum stored and serialized as one snake_case word.
macro_rules! word_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $word:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant),*
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),*
                }
            }

            pub fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

word_enum!(AuthorKind { Owner => "owner", Analyst => "analyst" });
word_enum!(ThreadState { Open => "open", Resolved => "resolved" });
word_enum!(JobState {
    Queued => "queued",
    Running => "running",
    Completed => "completed",
    Failed => "failed",
    Cancelled => "cancelled",
});
word_enum!(FailureCode {
    Timeout => "timeout",
    InvalidOutput => "invalid_output",
    ProviderUnavailable => "provider_unavailable",
    LeaseExpired => "lease_expired",
});
word_enum!(IntakeStatus {
    Processing => "processing",
    AwaitingReply => "awaiting_reply",
    BriefReady => "brief_ready",
    ReviewRequired => "review_required",
    ManualEdit => "manual_edit",
    Failed => "failed",
    Closed => "closed",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalystMessage {
    pub author_kind: AuthorKind,
    pub text: String,
}

/// What the analyst receives: task data only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalystInput {
    pub schema_version: u16,
    pub source_text: String,
    pub title: String,
    pub brief: Brief,
    pub locale: String,
    pub messages: Vec<AnalystMessage>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BriefPatch {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub expected_result: Option<String>,
    #[serde(default)]
    pub acceptance_criteria: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalystOutput {
    pub schema_version: u16,
    #[serde(default)]
    pub patch: BriefPatch,
    #[serde(default)]
    pub question: Option<String>,
}

/// The editable content of a task at one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    pub title: String,
    pub brief: Brief,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Merge {
    /// The current content with every patched value.
    pub next: Content,
    /// The fields whose current value differs from the patched one.
    pub changes: Vec<FieldChange>,
    /// Whether one of those fields was edited since the capture.
    pub conflict: bool,
}

fn merge_field<T: Clone + PartialEq + Serialize>(
    merge: (&mut Vec<FieldChange>, &mut bool),
    field: &str,
    captured: &T,
    current: &mut T,
    proposed: Option<T>,
) {
    let Some(proposed) = proposed else {
        return;
    };
    if *current == proposed {
        return;
    }
    *merge.1 |= current != captured;
    merge.0.push(FieldChange {
        field: field.to_owned(),
        before: json!(current),
        after: json!(proposed),
    });
    *current = proposed;
}

/// Applies `patch` field by field on `current`, against the content the analyst saw.
pub fn merge_patch(captured: &Content, current: &Content, patch: &BriefPatch) -> Merge {
    let mut next = current.clone();
    let mut changes = Vec::new();
    let mut conflict = false;
    let title = patch.title.as_ref().map(|title| title.trim().to_owned());
    merge_field(
        (&mut changes, &mut conflict),
        "title",
        &captured.title,
        &mut next.title,
        title,
    );
    merge_field(
        (&mut changes, &mut conflict),
        "notes",
        &captured.brief.notes,
        &mut next.brief.notes,
        patch.notes.clone(),
    );
    merge_field(
        (&mut changes, &mut conflict),
        "expected_result",
        &captured.brief.expected_result,
        &mut next.brief.expected_result,
        patch.expected_result.clone(),
    );
    merge_field(
        (&mut changes, &mut conflict),
        "acceptance_criteria",
        &captured.brief.acceptance_criteria,
        &mut next.brief.acceptance_criteria,
        patch.acceptance_criteria.clone(),
    );
    Merge {
        next,
        changes,
        conflict,
    }
}

fn is_valid_text(text: &str, limit: usize) -> bool {
    !text.contains('\0') && (1..=limit).contains(&text.trim().chars().count())
}

/// 1..=8000 characters after trimming, none of them NUL.
pub fn is_valid_source_text(text: &str) -> bool {
    is_valid_text(text, 8000)
}

/// 1..=4000 characters after trimming, none of them NUL.
pub fn is_valid_reply_text(text: &str) -> bool {
    is_valid_text(text, 4000)
}

/// The first nonblank line, trimmed and cut to 200 characters.
pub fn provisional_title(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let cut: String = line.chars().take(200).collect();
    cut.trim_end().to_owned()
}

/// The names of the fields that make an analyst result unacceptable for `current`.
pub fn invalid_output_fields(output: &AnalystOutput, current: &Content) -> Vec<&'static str> {
    let next = merge_patch(current, current, &output.patch).next;
    let mut fields = invalid_brief_fields(&next.brief);
    if output.schema_version != ANALYST_SCHEMA_VERSION {
        fields.push("schema_version");
    }
    if output.patch.title.is_some() && !is_valid_title(&next.title) {
        fields.push("title");
    }
    let refused = match &output.question {
        Some(question) => !is_valid_text(question, 1000),
        None => !next.brief.is_complete(),
    };
    if refused {
        fields.push("question");
    }
    fields
}

/// What the intake status is derived from.
#[derive(Debug, Clone, Copy)]
pub struct IntakeFacts {
    /// The task left draft.
    pub closed: bool,
    pub latest_job: JobState,
    pub pending_proposal: bool,
    pub open_thread: bool,
    pub brief_complete: bool,
}

pub fn intake_status(facts: IntakeFacts) -> IntakeStatus {
    if facts.closed {
        IntakeStatus::Closed
    } else if matches!(facts.latest_job, JobState::Queued | JobState::Running) {
        IntakeStatus::Processing
    } else if facts.pending_proposal {
        IntakeStatus::ReviewRequired
    } else if facts.latest_job == JobState::Failed {
        IntakeStatus::Failed
    } else if facts.open_thread {
        IntakeStatus::AwaitingReply
    } else if facts.brief_complete {
        IntakeStatus::BriefReady
    } else {
        IntakeStatus::ManualEdit
    }
}
