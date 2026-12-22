//! The structured brief of a task and the limits of its text.

use serde::{Deserialize, Serialize};

const SCHEMA_VERSION: u16 = 1;

fn schema_version() -> u16 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    #[serde(default = "schema_version")]
    pub schema_version: u16,
    #[serde(default)]
    pub expected_result: String,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

/// The brief of a draft that has none yet.
impl Default for Brief {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            expected_result: String::new(),
            acceptance_criteria: Vec::new(),
            notes: String::new(),
        }
    }
}

impl Brief {
    /// Whether the brief says enough for the task to be queued.
    pub fn is_complete(&self) -> bool {
        !self.expected_result.trim().is_empty() && !self.acceptance_criteria.is_empty()
    }
}

/// 1..=200 characters after trimming.
pub fn is_valid_title(title: &str) -> bool {
    (1..=200).contains(&title.trim().chars().count())
}

fn longer_than(text: &str, limit: usize) -> bool {
    text.chars().count() > limit
}

/// The names of the brief fields that break a limit.
pub fn invalid_brief_fields(brief: &Brief) -> Vec<&'static str> {
    let criteria = &brief.acceptance_criteria;
    [
        (
            brief.schema_version != SCHEMA_VERSION,
            "brief.schema_version",
        ),
        (
            longer_than(&brief.expected_result, 4000),
            "brief.expected_result",
        ),
        (
            criteria.len() > 20
                || criteria
                    .iter()
                    .any(|item| item.is_empty() || longer_than(item, 500)),
            "brief.acceptance_criteria",
        ),
        (longer_than(&brief.notes, 4000), "brief.notes"),
    ]
    .into_iter()
    .filter_map(|(broken, field)| broken.then_some(field))
    .collect()
}
