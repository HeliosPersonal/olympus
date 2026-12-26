//! The fixture world of the agent delivery slice (agent-delivery T10): a fake GitHub with its CI
//! completer, a restartable orchestrator over the real worker and PostgreSQL, a fake cluster, a
//! fixture check runner and the report. The `agent_slice_fixture` example includes it too.

mod checks;
mod ci;
mod cluster;
pub mod orchestrator;
pub mod report;
pub mod world;

use std::{fmt::Display, path::PathBuf};

use olympus_domain::ids::ProjectId;
use serde_json::{Value, json};

pub const REPOSITORY: &str = "fixture-owner/constant-learning";
pub const PROJECT_SLUG: &str = "constant-learning";
const CI_WORKFLOW: &str = "candidate-build.yml";
/// The release target of the project, its image and the producer of its build evidence.
const TARGET: &str = "constant-learning-production";
const IMAGE: &str = "ghcr.io/fixture-owner/constant-learning";
const BUILD_WORKFLOW: &str =
    "fixture-owner/constant-learning/.github/workflows/candidate-build.yml@refs/heads/main";
/// The fake GitHub as `world` keeps it, in the work directory.
const GITHUB_FILE: &str = "github.json";

/// Where the fixture keeps its files. `work` holds `cache/`, `worktrees/` and `scratch/`.
#[derive(Clone)]
pub struct Dirs {
    pub work: PathBuf,
    pub artifacts: PathBuf,
}

/// What an orchestrator needs to know of the world.
#[derive(Clone)]
pub struct WorldInfo {
    pub project_id: ProjectId,
    pub api_url: String,
    pub git_url: String,
    pub source_revision: String,
}

impl WorldInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "project_id": self.project_id.as_uuid().to_string(),
            "api_url": self.api_url,
            "git_url": self.git_url,
            "source_revision": self.source_revision,
        })
    }

    pub fn from_json(value: &Value) -> Result<WorldInfo, SliceError> {
        let text = |key: &str| {
            value[key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| SliceError::Setup(format!("the world has no {key}")))
        };
        let project = text("project_id")?
            .parse()
            .map_err(setup("the project id"))?;
        Ok(WorldInfo {
            project_id: ProjectId(project),
            api_url: text("api_url")?,
            git_url: text("git_url")?,
            source_revision: text("source_revision")?,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SliceError {
    #[error("{0}")]
    Setup(String),
    #[error("timed out: {0}")]
    Timeout(String),
}

/// A set-up failure that says what was being done.
fn setup<E: Display>(what: &str) -> impl FnOnce(E) -> SliceError {
    move |error| SliceError::Setup(format!("{what}: {error}"))
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/poc-agent-run")
}
