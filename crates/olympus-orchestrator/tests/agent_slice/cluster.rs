//! A `JobCluster` that plays the role inside `create`, as `olympus-runner` would, from the
//! fixture files. What it plays depends only on the envelope and the input bundle, so that a
//! restarted orchestrator sees the same agents.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use async_trait::async_trait;
use futures::StreamExt;
use olympus_app::{
    agent::{
        artifacts::CatalogArtifacts,
        ports::{AttemptArtifacts, JobWorkspace, ResultRequest},
    },
    agent_jobs::ports::{ClusterError, JobCluster, JobSpec},
    artifacts::{ArtifactCatalog, open, store::ArtifactStore},
};
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_jobs::{JobCondition, JobObservation, job_name},
    clock::Clock,
    domain::actor::Actor,
    ids::RunId,
    redact::SecretRegistry,
    workflow::{roles::Role, step_result::ArtifactRef},
};
use olympus_integrations::agent::GitJobWorkspace;
use olympus_platform::clock::SystemClock;
use olympus_postgres::PgArtifactCatalog;
use olympus_testkit::PvcStore;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::fixtures_dir;

const NAMESPACE: &str = "olympus-agents";
pub(super) const MODEL: &str = "claude-sonnet-5";
/// What the reworked developer adds, and the Oracle looks for.
const FIX_PATH: &str = "src/greeter-fix.txt";

type Failure = Box<dyn std::error::Error + Send + Sync>;

pub(super) struct FixtureCluster {
    catalog: Arc<PgArtifactCatalog>,
    store: Arc<PvcStore>,
    /// The accepted Jobs, each of them complete.
    jobs: Mutex<BTreeSet<String>>,
}

/// The fixture file with its placeholders filled.
fn fixture(name: &str, values: &[(&str, &str)]) -> Result<Value, Failure> {
    let mut text = std::fs::read_to_string(fixtures_dir().join(name))?;
    for (placeholder, value) in values {
        text = text.replace(placeholder, value);
    }
    Ok(serde_json::from_str(&text)?)
}

fn transcript() -> Vec<u8> {
    let message = |id: &str| {
        json!({
            "type": "assistant",
            "message": {
                "id": id,
                "model": MODEL,
                "usage": {"input_tokens": 100, "output_tokens": 10}
            },
            "parent_tool_use_id": null
        })
    };
    [
        json!({"type": "system", "subtype": "init", "mcp_servers": [], "model": MODEL}),
        message("msg_01"),
        message("msg_02"),
        json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": "done",
            "usage": {"input_tokens": 200, "output_tokens": 20}
        }),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect::<String>()
    .into_bytes()
}

/// Writes the files of the fixture into the clone. A file that already holds the fixture
/// content, as after the merge of an earlier run, gets a line that names this run instead, so
/// that every run contributes.
fn edit(repo: &Path, name: &str, run: RunId) -> Result<(), Failure> {
    let work = fixture(name, &[])?;
    for file in work["files"].as_array().ok_or("no files")? {
        let (Some(path), Some(content)) = (file["path"].as_str(), file["content"].as_str()) else {
            return Err("a file needs a path and content".into());
        };
        let target = repo.join(path);
        std::fs::create_dir_all(target.parent().ok_or("no parent")?)?;
        let content = match std::fs::read_to_string(&target) {
            Ok(old) if old.starts_with(content) => {
                format!("{old}Changed again by run {}.\n", run.as_uuid())
            }
            _ => content.to_owned(),
        };
        std::fs::write(target, content)?;
    }
    Ok(())
}

impl FixtureCluster {
    pub(super) fn new(catalog: Arc<PgArtifactCatalog>, store: Arc<PvcStore>) -> Self {
        Self {
            catalog,
            store,
            jobs: Mutex::default(),
        }
    }

    async fn read(&self, env: &TaskEnvelope, input: &ArtifactRef) -> Result<Vec<u8>, Failure> {
        let catalog: &dyn ArtifactCatalog = self.catalog.as_ref();
        let store: &dyn ArtifactStore = self.store.as_ref();
        let (_, mut object) = open(catalog, store, env.project_id, input.artifact_id).await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = object.stream.next().await {
            bytes.extend_from_slice(&chunk?);
        }
        Ok(bytes)
    }

    /// Clones the input bundle and does the work of the role in it. Returns the `data` and the
    /// findings of the result, and the bundle of the commit of a developer or QA.
    async fn work(
        &self,
        env: &TaskEnvelope,
    ) -> Result<(Option<Value>, Value, Option<Vec<u8>>), Failure> {
        let input = env.workspace_bundle.as_ref().ok_or("no workspace bundle")?;
        let scratch = TempDir::new()?;
        let bundle = scratch.path().join("workspace.bundle");
        std::fs::write(&bundle, self.read(env, input).await?)?;
        let repo = scratch.path().join("repo");
        let start = env.resume_sha.as_deref().unwrap_or(&env.source_revision);
        // reason: `git` is found as the process of the fixture finds it
        #[allow(clippy::disallowed_methods)]
        let path = std::env::var("PATH").ok();
        let workspace = GitJobWorkspace::default().with_search_path(path);
        workspace.clone_bundle(&bundle, &repo, start).await?;

        let none = json!([]);
        let file = match env.role {
            Role::Explorer => {
                let values = [("{{SOURCE_REVISION}}", env.source_revision.as_str())];
                let pack = fixture("context-pack.json", &values)?;
                return Ok((Some(pack), none, None));
            }
            Role::Analyst => {
                let input = env.inputs.iter().find(|input| input.name == "task.json");
                let task = self.read(env, input.ok_or("no task.json")?).await?;
                let task: Value = serde_json::from_slice(&task)?;
                let task_id = task["task_id"].as_str().ok_or("no task id")?;
                let revision = task["task_revision"].to_string();
                let pack = env.context_pack_id.ok_or("no context pack")?.to_string();
                let values = [
                    ("{{TASK_ID}}", task_id),
                    // A number: its quotes go with the placeholder.
                    ("\"{{TASK_REVISION}}\"", revision.as_str()),
                    ("{{PACK_ID}}", pack.as_str()),
                ];
                let brief = fixture("analyst-brief.json", &values)?;
                return Ok((Some(brief), none, None));
            }
            Role::Oracle => {
                // An earlier run may have merged its fix: only a change of this run counts.
                let base = scratch.path().join("base");
                workspace
                    .clone_bundle(&bundle, &base, &env.source_revision)
                    .await?;
                let fix = |tree: &Path| std::fs::read(tree.join(FIX_PATH)).ok();
                let review = if fix(&repo) != fix(&base) {
                    "oracle-1.json"
                } else {
                    "oracle-0.json"
                };
                let findings = fixture(review, &[])?["findings"].take();
                return Ok((None, findings, None));
            }
            Role::Developer if env.resume_sha.is_some() => "developer-1.json",
            Role::Developer => "developer-0.json",
            Role::Qa => "qa-0.json",
        };
        edit(&repo, file, env.run_id)?;
        let out = scratch.path().join("result.bundle");
        let registry = SecretRegistry::new();
        let commit = workspace
            .bundle_result(ResultRequest {
                input_bundle: &bundle,
                tree: &repo,
                start,
                message: "agent work",
                registry: &registry,
                out: &out,
            })
            .await?;
        let result = match commit {
            Some(_) => Some(std::fs::read(&out)?),
            None => None,
        };
        Ok((None, none, result))
    }

    async fn play(&self, spec: &JobSpec) -> Result<(), Failure> {
        let env: TaskEnvelope = serde_json::from_slice(&spec.envelope)?;
        let (data, findings, bundle) = self.work(&env).await?;
        let mut result = json!({
            "schema_version": 1,
            "status": "succeeded",
            "summary": "Done.",
            "files": [],
            "findings": findings
        });
        if let Some(data) = data {
            result["data"] = data;
        }
        let sink = CatalogArtifacts::new(
            self.catalog.clone(),
            self.store.clone(),
            Arc::new(SystemClock),
            env.project_id,
            env.run_id,
            env.step_id,
            env.attempt_id,
            Actor::Orchestrator("agent-slice".into()),
        );
        if let Some(bundle) = bundle {
            sink.put("result.bundle", "application/x-git-bundle", bundle)
                .await?;
        }
        sink.put(
            "agent-result.json",
            "application/vnd.olympus.agent-result+json",
            result.to_string().into_bytes(),
        )
        .await?;
        sink.put(
            &format!("transcript-{}.jsonl", env.attempt_id),
            "application/x-olympus-transcript",
            transcript(),
        )
        .await?;
        Ok(())
    }

    fn jobs(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl JobCluster for FixtureCluster {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError> {
        let name = job_name(spec.attempt_id);
        if self.jobs().contains(&name) {
            return Ok(());
        }
        self.play(spec).await.map_err(|error| {
            tracing::error!(%error, "the fixture agent failed");
            ClusterError::Unavailable(error)
        })?;
        self.jobs().insert(name);
        Ok(())
    }

    async fn observe(&self, job_name: &str) -> Result<Option<JobObservation>, ClusterError> {
        Ok(self.jobs().contains(job_name).then(|| JobObservation {
            created_at: SystemClock.now(),
            condition: Some(JobCondition::Complete),
            pod: None,
        }))
    }

    async fn delete(&self, job_name: &str) -> Result<(), ClusterError> {
        self.jobs().remove(job_name);
        Ok(())
    }

    async fn job_names(&self) -> Result<Vec<String>, ClusterError> {
        Ok(self.jobs().iter().cloned().collect())
    }
}
