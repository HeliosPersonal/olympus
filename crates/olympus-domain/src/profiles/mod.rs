//! Role profiles: the client, model, instructions, tools and budget a role runs with.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    agent_contract::{ClientKind, Effort, ToolName, has_repeats, is_model},
    ids::ProjectId,
    workflow::roles::Role,
};

const MAX_INSTRUCTIONS_CHARS: usize = 32_768;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileBudget {
    pub max_turns: u32,
    pub max_tokens: Option<u64>,
    pub max_wall_ms: u64,
    pub max_run_tokens: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailoverPolicy {
    pub allow_account_failover: bool,
    pub allow_runtime_failover: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProfile {
    pub project_id: ProjectId,
    pub role: Role,
    pub profile_key: String,
    pub client: ClientKind,
    pub model: String,
    pub effort: Option<Effort>,
    pub instructions: String,
    pub tools: Vec<ToolName>,
    pub budget: ProfileBudget,
    pub failover: FailoverPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRevision {
    pub id: Uuid,
    pub revision: i32,
    pub published_by: String,
    pub published_at: DateTime<Utc>,
    pub profile: NewProfile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileProblem {
    InvalidKey,
    InvalidModel,
    InvalidBudget(&'static str),
    InvalidInstructions,
    InvalidTools,
}

/// `^[a-z][a-z0-9_]{0,62}$`
fn is_key(key: &str) -> bool {
    key.len() <= 63
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Mirrors the checks of `role_profile_revision`.
pub fn validate_profile(profile: &NewProfile) -> Result<(), Vec<ProfileProblem>> {
    let mut problems = Vec::new();
    let mut require = |ok: bool, problem: ProfileProblem| {
        if !ok {
            problems.push(problem);
        }
    };
    let budget = &profile.budget;
    require(is_key(&profile.profile_key), ProfileProblem::InvalidKey);
    require(is_model(&profile.model), ProfileProblem::InvalidModel);
    require(
        (1..=MAX_INSTRUCTIONS_CHARS).contains(&profile.instructions.chars().count()),
        ProfileProblem::InvalidInstructions,
    );
    require(
        (1..=200).contains(&budget.max_turns),
        ProfileProblem::InvalidBudget("max_turns"),
    );
    require(
        (60_000..=7_200_000).contains(&budget.max_wall_ms),
        ProfileProblem::InvalidBudget("max_wall_ms"),
    );
    require(
        budget.max_tokens != Some(0),
        ProfileProblem::InvalidBudget("max_tokens"),
    );
    require(
        budget.max_run_tokens != Some(0),
        ProfileProblem::InvalidBudget("max_run_tokens"),
    );
    require(
        !has_repeats(&profile.tools)
            && profile.tools.iter().all(|t| t.is_allowed_for(profile.role)),
        ProfileProblem::InvalidTools,
    );
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}
