//! A `JobCluster` that plays the scripted role inside `create`, as `olympus-runner` would:
//! it clones the input bundle, commits files, and uploads the result bundle, the agent result
//! and the transcript as artifacts of the attempt.

use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use olympus_app::{
    agent::{
        artifacts::CatalogArtifacts,
        ports::{AttemptArtifacts, JobWorkspace, ResultRequest},
    },
    agent_jobs::ports::{ClusterError, JobCluster, JobSpec},
    artifacts::{ArtifactCatalog, open, store::ArtifactStore},
};
use olympus_blobstore::PvcStore;
use olympus_domain::{
    agent_contract::TaskEnvelope,
    agent_jobs::{JobCondition, JobObservation, PodObservation, Terminated},
    clock::Clock,
    ids::{ArtifactId, ProjectId, RunId},
    redact::SecretRegistry,
    workflow::roles::Role,
};
use olympus_integrations::agent::GitJobWorkspace;
use olympus_postgres::PgArtifactCatalog;
use olympus_testkit::ManualClock;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::Notify;

use crate::support::{COMMANDS, DEVELOPER_PATH, MODEL, NAMESPACE, QA_PATH, actor, git};

pub const RESULT_NAME: &str = "agent-result.json";
pub const RESULT_MEDIA: &str = "application/vnd.olympus.agent-result+json";
pub const BUNDLE_NAME: &str = "result.bundle";
pub const BUNDLE_MEDIA: &str = "application/x-git-bundle";
pub const TRANSCRIPT_MEDIA: &str = "application/x-olympus-transcript";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

impl Upload {
    pub fn new(name: &str, media_type: &str, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            name: name.to_owned(),
            media_type: media_type.to_owned(),
            bytes: bytes.into(),
        }
    }
}

/// What the agent of one Job changes and answers.
pub struct Work {
    /// Written into the clone; a developer or QA commit is bundled from them.
    pub edits: Vec<(String, String)>,
    /// The `AgentResultBody`.
    pub result: Value,
    /// The model that the transcript reports.
    pub model: String,
    /// The agent token of the attempt, as the Job holds it.
    pub token: String,
    /// Commits made one after the other before the result, each a list of files to write, or to
    /// remove with `None`. With any, the Job makes its own bundle, as a test command of an agent
    /// can, so that no scan of the runner sees it.
    pub history: Vec<Commit>,
    /// The message of each commit of `history`.
    pub message: String,
}

pub type Commit = Vec<(String, Option<String>)>;

#[derive(Debug, Clone, Default)]
pub enum End {
    #[default]
    Complete,
    /// The Job runs until the test drops the step.
    Hang,
    Exit {
        code: i32,
        message: Option<String>,
    },
    Evicted,
    OutOfMemory,
    /// The namespace quota is used up, so no Job is created.
    NoQuota,
}

type WorkChange = Box<dyn FnOnce(&mut Work) + Send>;
type UploadChange = Box<dyn FnOnce(&mut Vec<Upload>) + Send>;

/// How one Job differs from the standard play of its role.
#[derive(Default)]
pub struct Act {
    work: Option<WorkChange>,
    uploads: Option<UploadChange>,
    end: End,
    /// The stored object of this artifact is altered after the upload.
    damage: Option<&'static str>,
}

impl Act {
    pub fn work(change: impl FnOnce(&mut Work) + Send + 'static) -> Self {
        Self {
            work: Some(Box::new(change)),
            ..Self::default()
        }
    }

    /// The act with a change of the work, for an act that only changes uploads or the end.
    pub fn and_work(mut self, change: impl FnOnce(&mut Work) + Send + 'static) -> Self {
        self.work = Some(Box::new(change));
        self
    }

    /// The act with another end of the Job.
    pub fn and_end(mut self, end: End) -> Self {
        self.end = end;
        self
    }

    pub fn uploads(change: impl FnOnce(&mut Vec<Upload>) + Send + 'static) -> Self {
        Self {
            uploads: Some(Box::new(change)),
            ..Self::default()
        }
    }

    pub fn ending(end: End) -> Self {
        Self {
            end,
            ..Self::default()
        }
    }

    pub fn damaging(name: &'static str) -> Self {
        Self {
            damage: Some(name),
            ..Self::default()
        }
    }
}

/// An accepted Job.
#[derive(Debug, Clone)]
pub struct Seen {
    pub job_name: String,
    pub envelope: TaskEnvelope,
    /// The agent token that the Job was given.
    pub token: String,
    /// The content of each input artifact by name.
    pub inputs: BTreeMap<String, Vec<u8>>,
}

pub struct FakeCluster {
    catalog: Arc<PgArtifactCatalog>,
    store: Arc<PvcStore>,
    /// The directory of the store, to damage a stored object.
    store_root: PathBuf,
    clock: Arc<ManualClock>,
    /// Numbers the changes, so that each commit of a developer or QA is a new one.
    round: AtomicU32,
    acts: Mutex<Vec<(Role, Act)>>,
    seen: Mutex<Vec<Seen>>,
    ends: Mutex<BTreeMap<String, End>>,
    deleted: Mutex<HashSet<String>>,
    hanging: Notify,
}

pub async fn read_artifact(
    catalog: &dyn ArtifactCatalog,
    store: &dyn ArtifactStore,
    project: ProjectId,
    artifact: ArtifactId,
) -> Vec<u8> {
    let (_, mut object) = open(catalog, store, project, artifact)
        .await
        .expect("open an artifact");
    let mut bytes = Vec::new();
    while let Some(chunk) = object.stream.next().await {
        let chunk: Bytes = chunk.expect("read an artifact");
        bytes.extend_from_slice(&chunk);
    }
    bytes
}

fn pack_data(source_revision: &str) -> Value {
    json!({
        "schema_version": 1,
        "source_revision": source_revision,
        "files": [{"path": "src/lib.rs", "start_line": 1, "end_line": 3, "why": "Crate root."}],
        "conventions": [],
        "test_commands": COMMANDS,
        "decisions": ["ARCH-08"],
        "prior_findings": [],
        "similar_tasks": []
    })
}

fn brief_data(task: &Value, context_pack: uuid::Uuid) -> Value {
    json!({
        "schema_version": 1,
        "task_id": task["task_id"],
        "task_revision": task["task_revision"],
        "context_pack_id": context_pack,
        "criteria": [{"id": "AC-1", "text": "The feature works as the analyst described it."}],
        "cases": [{
            "id": "C-1",
            "criterion_ids": ["AC-1"],
            "description": "Call the feature and read its answer back.",
            "expected": "The answer is the described one."
        }],
        "interfaces": [{
            "path": DEVELOPER_PATH,
            "symbol": "feature",
            "kind": "function",
            "signature": "pub fn feature()"
        }]
    })
}

pub fn finding(kind: &str, severity: &str, summary: &str, detail: Value) -> Value {
    json!({
        "kind": kind,
        "severity": severity,
        "summary": summary,
        "responsible": "developer",
        "detail": detail
    })
}

fn transcript(model: &str) -> Vec<u8> {
    let message = |id: &str| {
        json!({
            "type": "assistant",
            "message": {
                "id": id,
                "model": model,
                "usage": {"input_tokens": 100, "output_tokens": 10}
            },
            "parent_tool_use_id": null
        })
    };
    let lines = [
        json!({"type": "system", "subtype": "init", "mcp_servers": [], "model": model}),
        message("msg_01"),
        message("msg_02"),
        json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": "done",
            "usage": {"input_tokens": 200, "output_tokens": 20}
        }),
    ];
    lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>()
        .into_bytes()
}

impl FakeCluster {
    pub fn new(
        catalog: Arc<PgArtifactCatalog>,
        store: Arc<PvcStore>,
        store_root: PathBuf,
        clock: Arc<ManualClock>,
    ) -> Self {
        Self {
            catalog,
            store,
            store_root,
            clock,
            round: AtomicU32::new(0),
            acts: Mutex::default(),
            seen: Mutex::default(),
            ends: Mutex::default(),
            deleted: Mutex::default(),
            hanging: Notify::new(),
        }
    }

    /// Alters the stored object of this artifact and of no other, keeping its length. Equal
    /// content of an earlier run must stay as it is.
    async fn damage(&self, project: ProjectId, artifact: ArtifactId) {
        let (_, key) = self
            .catalog
            .find(project, artifact)
            .await
            .expect("find the artifact")
            .expect("a stored artifact");
        let path = self.store_root.join("objects").join(key.as_str());
        let mut content = std::fs::read(&path).expect("read the object");
        content[0] ^= 1;
        std::fs::remove_file(&path).expect("remove the object");
        std::fs::write(&path, content).expect("alter the object");
    }

    /// The next Job of the role plays `act`.
    pub fn script(&self, role: Role, act: Act) {
        self.acts.lock().expect("acts").push((role, act));
    }

    pub fn seen(&self, run: RunId, role: Role) -> Vec<Seen> {
        let seen = self.seen.lock().expect("seen");
        seen.iter()
            .filter(|job| job.envelope.run_id == run && job.envelope.role == role)
            .cloned()
            .collect()
    }

    pub fn was_deleted(&self, job_name: &str) -> bool {
        self.deleted.lock().expect("deleted").contains(job_name)
    }

    /// Waits until a hanging Job has been looked at, so after its submission.
    pub async fn hanging(&self) {
        self.hanging.notified().await;
    }

    fn next_act(&self, role: Role) -> Act {
        let mut acts = self.acts.lock().expect("acts");
        match acts.iter().position(|(scripted, _)| *scripted == role) {
            Some(at) => acts.remove(at).1,
            None => Act::default(),
        }
    }

    fn standard(
        &self,
        env: &TaskEnvelope,
        inputs: &BTreeMap<String, Vec<u8>>,
        token: &str,
    ) -> Work {
        let round = self.round.fetch_add(1, Ordering::SeqCst) + 1;
        let mut edits = Vec::new();
        let mut data = None;
        match env.role {
            Role::Explorer => data = Some(pack_data(&env.source_revision)),
            Role::Analyst => {
                let task: Value = serde_json::from_slice(&inputs["task.json"]).expect("task.json");
                let pack = env.context_pack_id.expect("the analyst has a context pack");
                data = Some(brief_data(&task, pack));
            }
            Role::Developer => edits.push((
                DEVELOPER_PATH.to_owned(),
                format!("pub fn feature() {{}}\n// round {round}\n"),
            )),
            Role::Qa => edits.push((
                QA_PATH.to_owned(),
                format!("#[test]\nfn feature() {{}}\n// round {round}\n"),
            )),
            Role::Oracle => {}
        }
        let mut result = json!({
            "schema_version": 1,
            "status": "succeeded",
            "summary": "Done.",
            "files": [],
            "findings": []
        });
        if let Some(data) = data {
            result["data"] = data;
        }
        Work {
            edits,
            result,
            model: MODEL.to_owned(),
            token: token.to_owned(),
            history: Vec::new(),
            message: "agent work".to_owned(),
        }
    }

    async fn bundle(&self, env: &TaskEnvelope, work: &Work) -> Option<Vec<u8>> {
        let input = env.workspace_bundle.as_ref()?;
        let scratch = TempDir::new().expect("job directory");
        let bytes = read_artifact(
            self.catalog.as_ref(),
            self.store.as_ref(),
            env.project_id,
            input.artifact_id,
        )
        .await;
        let bundle = scratch.path().join("workspace.bundle");
        std::fs::write(&bundle, bytes).expect("write the input bundle");
        let repo = scratch.path().join("repo");
        let start = env.resume_sha.as_deref().unwrap_or(&env.source_revision);
        // `git` is found as the test process finds it.
        #[allow(clippy::disallowed_methods)]
        let path = std::env::var("PATH").ok();
        let workspace = GitJobWorkspace::default().with_search_path(path);
        workspace
            .clone_bundle(&bundle, &repo, start)
            .await
            .expect("the input bundle holds the start commit");
        if !matches!(env.role, Role::Developer | Role::Qa) {
            return None;
        }
        let out = scratch.path().join(BUNDLE_NAME);
        if !work.history.is_empty() {
            for commit in &work.history {
                for (path, content) in commit {
                    let target = repo.join(path);
                    match content {
                        Some(content) => {
                            std::fs::create_dir_all(target.parent().expect("a parent"))
                                .expect("a directory");
                            std::fs::write(target, content).expect("write a file");
                        }
                        None => std::fs::remove_file(target).expect("remove a file"),
                    }
                }
                git(&repo, &["add", "--all", "--force"]);
                git(&repo, &["commit", "--quiet", "--message", &work.message]);
            }
            let target = out.to_str().expect("a UTF-8 path");
            let base = format!("^{start}");
            git(
                &repo,
                &["bundle", "create", "--quiet", target, "HEAD", &base],
            );
            return Some(std::fs::read(&out).expect("read the result bundle"));
        }
        for (path, content) in &work.edits {
            let target = repo.join(path);
            std::fs::create_dir_all(target.parent().expect("a parent")).expect("a directory");
            std::fs::write(target, content).expect("write a file");
        }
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
            .await
            .expect("bundle the result");
        commit.map(|_| std::fs::read(&out).expect("read the result bundle"))
    }

    async fn play(&self, spec: &JobSpec, job_name: &str, mut act: Act) {
        let env: TaskEnvelope =
            serde_json::from_slice(&spec.envelope).expect("the envelope of the Job");
        let mut inputs = BTreeMap::new();
        for input in &env.inputs {
            let bytes = read_artifact(
                self.catalog.as_ref(),
                self.store.as_ref(),
                env.project_id,
                input.artifact_id,
            )
            .await;
            inputs.insert(input.name.clone(), bytes);
        }
        let mut work = self.standard(&env, &inputs, &spec.token);
        if let Some(change) = act.work.take() {
            change(&mut work);
        }
        let mut uploads = Vec::new();
        if let Some(bytes) = self.bundle(&env, &work).await {
            uploads.push(Upload::new(BUNDLE_NAME, BUNDLE_MEDIA, bytes));
        }
        uploads.push(Upload::new(
            RESULT_NAME,
            RESULT_MEDIA,
            work.result.to_string(),
        ));
        uploads.push(Upload::new(
            &format!("transcript-{}.jsonl", env.attempt_id),
            TRANSCRIPT_MEDIA,
            transcript(&work.model),
        ));
        if let Some(change) = act.uploads.take() {
            change(&mut uploads);
        }
        let sink = CatalogArtifacts::new(
            self.catalog.clone(),
            self.store.clone(),
            self.clock.clone(),
            env.project_id,
            env.run_id,
            env.step_id,
            env.attempt_id,
            actor(),
        );
        for upload in uploads {
            let stored = sink
                .put(&upload.name, &upload.media_type, upload.bytes.clone())
                .await
                .expect("upload an artifact");
            if act.damage == Some(upload.name.as_str()) {
                self.damage(env.project_id, stored.artifact_id).await;
            }
        }
        self.seen.lock().expect("seen").push(Seen {
            job_name: job_name.to_owned(),
            envelope: env,
            token: spec.token.clone(),
            inputs,
        });
    }
}

fn job_name(spec: &JobSpec) -> String {
    olympus_domain::agent_jobs::job_name(spec.attempt_id)
}

#[async_trait]
impl JobCluster for FakeCluster {
    fn namespace(&self) -> &str {
        NAMESPACE
    }

    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError> {
        let name = job_name(spec);
        if self.ends.lock().expect("ends").contains_key(&name) {
            return Ok(());
        }
        let act = self.next_act(spec.role.expect("an agent Job"));
        let end = act.end.clone();
        if matches!(end, End::NoQuota) {
            return Err(ClusterError::Quota);
        }
        self.play(spec, &name, act).await;
        self.ends.lock().expect("ends").insert(name, end);
        Ok(())
    }

    async fn observe(&self, job_name: &str) -> Result<Option<JobObservation>, ClusterError> {
        if self.was_deleted(job_name) {
            return Ok(None);
        }
        let Some(end) = self.ends.lock().expect("ends").get(job_name).cloned() else {
            return Ok(None);
        };
        let now = self.clock.now();
        let pod = |evicted, terminated| PodObservation {
            created_at: now,
            evicted,
            waiting_reason: None,
            terminated,
        };
        let failed = Some(JobCondition::Failed {
            reason: "BackoffLimitExceeded".to_owned(),
        });
        let (condition, pod) = match end {
            End::Complete => (Some(JobCondition::Complete), None),
            End::Hang => {
                self.hanging.notify_one();
                (None, Some(pod(false, None)))
            }
            End::Evicted => (failed, Some(pod(true, None))),
            End::Exit { code, message } => {
                let terminated = Terminated {
                    exit_code: code,
                    reason: None,
                    message,
                };
                (failed, Some(pod(false, Some(terminated))))
            }
            End::OutOfMemory => {
                let terminated = Terminated {
                    exit_code: 137,
                    reason: Some("OOMKilled".to_owned()),
                    message: None,
                };
                (failed, Some(pod(false, Some(terminated))))
            }
            End::NoQuota => return Ok(None),
        };
        Ok(Some(JobObservation {
            created_at: now,
            condition,
            pod,
        }))
    }

    async fn delete(&self, job_name: &str) -> Result<(), ClusterError> {
        self.deleted
            .lock()
            .expect("deleted")
            .insert(job_name.to_owned());
        Ok(())
    }

    async fn job_names(&self) -> Result<Vec<String>, ClusterError> {
        Ok(self.ends.lock().expect("ends").keys().cloned().collect())
    }
}
