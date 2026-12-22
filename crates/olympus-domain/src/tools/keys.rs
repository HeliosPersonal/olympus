//! The keys that name one external write, so that it is not applied twice.

use std::fmt::Write;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::operation::{Operation, ToolRequest};
use crate::ids::RunId;

/// What a call writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WriteTarget {
    Push {
        branch: String,
        sha: String,
    },
    PrOpen {
        head: String,
        base: String,
        title_sha256: String,
        body_sha256: String,
    },
    PrUpdate {
        number: i32,
        patch_sha256: String,
    },
    Ci {
        workflow: String,
        git_ref: String,
        head_sha: String,
    },
}

pub fn write_target(request: &ToolRequest) -> WriteTarget {
    let branch = request.branch.clone();
    match &request.operation {
        Operation::GitPush { head_sha } => WriteTarget::Push {
            branch,
            sha: head_sha.clone(),
        },
        Operation::PrOpen { base, title, body } => WriteTarget::PrOpen {
            head: branch,
            base: base.clone(),
            title_sha256: digest(title),
            body_sha256: digest(body),
        },
        Operation::PrUpdate {
            number,
            title,
            body,
        } => WriteTarget::PrUpdate {
            number: *number,
            // The compact JSON array `[title,body]`.
            patch_sha256: digest(&serde_json::json!([title, body]).to_string()),
        },
        Operation::CiStart { workflow, head_sha } => WriteTarget::Ci {
            workflow: workflow.clone(),
            git_ref: branch,
            head_sha: head_sha.clone(),
        },
    }
}

pub fn operation_key(run: RunId, node_key: &str, iteration: i32, target: &WriteTarget) -> String {
    let what = match target {
        WriteTarget::Push { branch, sha } => format!("push:{branch}@{}", short(sha)),
        WriteTarget::PrOpen { head, .. } => format!("pr_open:{head}"),
        WriteTarget::PrUpdate {
            number,
            patch_sha256,
        } => format!("pr_update:#{number}@{}", short(patch_sha256)),
        WriteTarget::Ci {
            workflow, head_sha, ..
        } => format!("ci:{workflow}@{}", short(head_sha)),
    };
    format!("{run}:{node_key}:{iteration}:{what}")
}

/// The key that a CI run gets as its input.
pub fn ci_input(run: RunId, node_key: &str, iteration: i32, head_sha: &str) -> String {
    format!("{run}:{node_key}:{iteration}:ci:{head_sha}")
}

fn short(hex: &str) -> &str {
    hex.get(..12).unwrap_or(hex)
}

fn digest(text: &str) -> String {
    let bytes = Sha256::digest(text.as_bytes());
    bytes.iter().fold(String::new(), |mut hex, byte| {
        // Writing to a string cannot fail.
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}
