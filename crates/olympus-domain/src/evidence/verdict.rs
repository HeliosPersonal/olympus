//! What a verdict binds, and who owns the acceptance checks of the composed tree.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::checks::{CheckResult, VerdictOutcome};
use crate::ids::{ArtifactId, AttemptId, ProjectId, RunId, StepId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeEntry {
    pub path: String,
    pub mode: String,
    pub object_id: String,
}

/// The composed tree must hold exactly the entries of QA in the QA paths. `Err` names every
/// path that is missing, added or changed, sorted and once.
pub fn check_qa_ownership(qa: &[TreeEntry], composed: &[TreeEntry]) -> Result<(), Vec<String>> {
    fn keys(entries: &[TreeEntry]) -> BTreeSet<(&str, &str, &str)> {
        entries
            .iter()
            .map(|entry| (&*entry.path, &*entry.mode, &*entry.object_id))
            .collect()
    }
    let paths: BTreeSet<&str> = keys(qa)
        .symmetric_difference(&keys(composed))
        .map(|(path, _, _)| *path)
        .collect();
    if paths.is_empty() {
        Ok(())
    } else {
        Err(paths.into_iter().map(str::to_owned).collect())
    }
}

/// Holds no text of the task or of the repository.
pub fn composition_message(
    run: RunId,
    brief_revision: i32,
    developer_sha: &str,
    qa_sha: &str,
) -> String {
    format!(
        "Olympus composition\n\nrun: {run}\nbrief: {brief_revision}\ndeveloper: {developer_sha}\nqa: {qa_sha}\n"
    )
}

/// The ref that keeps the composed commit.
pub fn verify_ref(run: RunId, composed_sha: &str) -> String {
    format!("refs/olympus/verify/{run}/{composed_sha}")
}

/// The stored result of the checks of one composed commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerdictRow {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub run_id: RunId,
    pub task_id: TaskId,
    pub step_id: StepId,
    pub attempt_id: AttemptId,
    pub analyst_brief_id: Uuid,
    pub brief_revision: i32,
    pub base_sha: String,
    pub developer_sha: String,
    pub qa_sha: String,
    pub parent_composed_sha: Option<String>,
    pub composed_commit_sha: String,
    pub composed_tree_sha: String,
    pub outcome: VerdictOutcome,
    pub runner_environment: String,
    pub checks: Vec<CheckResult>,
    pub qa_check_manifest: Vec<TreeEntry>,
    pub evidence_artifact_id: ArtifactId,
}

/// The evidence artifact of a verdict.
#[derive(Debug, Serialize)]
pub struct EvidenceDoc<'a> {
    /// 1.
    pub schema_version: u16,
    pub run_id: RunId,
    pub task_id: TaskId,
    pub analyst_brief_id: Uuid,
    pub brief_revision: i32,
    pub base_sha: &'a str,
    pub developer_sha: &'a str,
    pub qa_sha: &'a str,
    pub composed_commit_sha: &'a str,
    pub composed_tree_sha: &'a str,
    pub environment: &'a str,
    pub checks: &'a [CheckResult],
    pub qa_check_manifest: &'a [TreeEntry],
}
