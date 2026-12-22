//! Roles of the agents that work on a run.

use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Explorer,
    Analyst,
    Developer,
    Qa,
    Oracle,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown role {0:?}")]
pub struct UnknownRoleError(pub String);

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Explorer => "explorer",
            Self::Analyst => "analyst",
            Self::Developer => "developer",
            Self::Qa => "qa",
            Self::Oracle => "oracle",
        }
    }
}

impl FromStr for Role {
    type Err = UnknownRoleError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        [
            Self::Explorer,
            Self::Analyst,
            Self::Developer,
            Self::Qa,
            Self::Oracle,
        ]
        .into_iter()
        .find(|role| role.as_str() == value)
        .ok_or_else(|| UnknownRoleError(value.to_owned()))
    }
}
