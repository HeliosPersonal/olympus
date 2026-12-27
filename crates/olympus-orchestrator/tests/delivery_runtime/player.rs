//! Plays each Job of the fake cluster the way `olympus-runner` does: it reads the attempt Secret,
//! downloads inputs and uploads artifacts through the real API with the Job's own token, and only
//! then reports the Job complete. It runs in the test process, outside both product processes.

use std::{collections::BTreeSet, path::Path};

use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_app::agent::ports::{AgentApi, AttemptArtifacts, JobWorkspace, ResultRequest};
use olympus_domain::{
    agent_contract::TaskEnvelope, evidence::CheckSpec, redact::SecretRegistry,
    workflow::roles::Role,
};
use olympus_integrations::agent::{
    GitJobWorkspace,
    http_api::{AttemptScope, HttpAgentApi},
};
use olympus_testkit::fake_cluster::FakeCluster;
use serde_json::{Value, json};

const DEVELOPER_PATH: &str = "src/feature.rs";
const QA_PATH: &str = "tests/acceptance/feature.rs";
const TEST_COMMANDS: [&str; 1] = ["cargo test"];

#[derive(Default)]
pub struct Player {
    done: BTreeSet<String>,
    /// The role of every played Job, `checks` for a check Job.
    pub played: Vec<String>,
}

impl Player {
    /// Plays every Job that has its Secret and was not played yet.
    pub async fn play(&mut self, cluster: &FakeCluster, api_url: &str) {
        for job in cluster.jobs() {
            let name = job["metadata"]["name"].as_str().expect("name").to_owned();
            let uid = job["metadata"]["uid"].clone();
            let Some(secret) = cluster
                .secrets()
                .into_iter()
                .find(|secret| secret["metadata"]["ownerReferences"][0]["uid"] == uid)
            else {
                continue;
            };
            if !self.done.insert(name.clone()) {
                continue;
            }
            let data = |key: &str| {
                STANDARD
                    .decode(secret["data"][key].as_str().expect("secret data"))
                    .expect("base64")
            };
            let token = String::from_utf8(data("token")).expect("token");
            let role = job["metadata"]["labels"]["olympus.dev/agent-role"]
                .as_str()
                .expect("role label")
                .to_owned();
            if role == "checks" {
                checks(api_url, token, &data("envelope.json")).await;
            } else {
                agent(api_url, token, &data("envelope.json")).await;
            }
            cluster.apply(&name, &completed());
            self.played.push(role);
        }
    }
}

fn completed() -> Value {
    json!({
        "job_age_seconds": 0,
        "job_status": {"succeeded": 1, "conditions": [{"type": "Complete", "status": "True"}]},
        "pods": [{"age_seconds": 0, "status": {"phase": "Succeeded", "containerStatuses": [
            {"name": "agent", "state": {"terminated": {"exitCode": 0}}}
        ]}}]
    })
}

async fn checks(api_url: &str, token: String, spec: &[u8]) {
    let spec: CheckSpec = serde_json::from_slice(spec).expect("check spec");
    let scope = AttemptScope {
        project_id: spec.project_id,
        run_id: spec.run_id,
        step_id: spec.step_id,
        attempt_id: spec.attempt_id,
    };
    let api = HttpAgentApi::new(api_url, token, scope).expect("agent API client");
    let scratch = tempfile::tempdir().expect("job directory");
    api.download_input(&spec.bundle, &scratch.path().join("input.bundle"))
        .await
        .expect("download the check input");
    let results: Vec<Value> = spec
        .commands
        .iter()
        .map(|command| {
            json!({"command": command, "exit_kind": "ok", "exit_code": 0, "duration_ms": 5,
                "stdout_tail": "", "stderr_tail": "", "skipped_tests": []})
        })
        .collect();
    let report = json!({"environment": "fixture", "results": results});
    api.put(
        "check-report.json",
        "application/vnd.olympus.check-report+json",
        report.to_string().into_bytes(),
    )
    .await
    .expect("upload the check report");
}

async fn agent(api_url: &str, token: String, envelope: &[u8]) {
    let env: TaskEnvelope = serde_json::from_slice(envelope).expect("envelope");
    let scope = AttemptScope {
        project_id: env.project_id,
        run_id: env.run_id,
        step_id: env.step_id,
        attempt_id: env.attempt_id,
    };
    let api = HttpAgentApi::new(api_url, token, scope).expect("agent API client");
    let scratch = tempfile::tempdir().expect("job directory");
    let mut data = None;
    if env.role == Role::Analyst {
        let task = env
            .inputs
            .iter()
            .find(|input| input.name == "task.json")
            .expect("task.json input");
        let path = scratch.path().join("task.json");
        api.download_input(task, &path)
            .await
            .expect("download task");
        let task: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read task")).expect("task JSON");
        data = Some(json!({
            "schema_version": 1,
            "task_id": task["task_id"],
            "task_revision": task["task_revision"],
            "context_pack_id": env.context_pack_id.expect("context pack"),
            "criteria": [{"id": "AC-1", "text": "The feature works as the analyst described it."}],
            "cases": [{"id": "C-1", "criterion_ids": ["AC-1"],
                "description": "Call the feature and read its answer back.",
                "expected": "The answer is the described one."}],
            "interfaces": [{"path": DEVELOPER_PATH, "symbol": "feature", "kind": "function",
                "signature": "pub fn feature()"}]
        }));
    }
    if env.role == Role::Explorer {
        data = Some(json!({
            "schema_version": 1,
            "source_revision": env.source_revision,
            "files": [{"path": "README.md", "start_line": 1, "end_line": 1, "why": "Readme."}],
            "conventions": [], "test_commands": TEST_COMMANDS, "decisions": ["ARCH-08"],
            "prior_findings": [], "similar_tasks": []
        }));
    }

    if let Some(bundle) = &env.workspace_bundle {
        let input = scratch.path().join("workspace.bundle");
        api.download_input(bundle, &input)
            .await
            .expect("download the workspace");
        let repo = scratch.path().join("repo");
        let start = env.resume_sha.as_deref().unwrap_or(&env.source_revision);
        // `git` is found as the test process finds it.
        #[allow(clippy::disallowed_methods)]
        let path = std::env::var("PATH").ok();
        let workspace = GitJobWorkspace::default().with_search_path(path);
        workspace
            .clone_bundle(&input, &repo, start)
            .await
            .expect("clone the workspace");
        let edit = match env.role {
            Role::Developer => Some((DEVELOPER_PATH, "pub fn feature() {}\n")),
            Role::Qa => Some((QA_PATH, "#[test]\nfn feature() {}\n")),
            _ => None,
        };
        if let Some((path, content)) = edit {
            let target = repo.join(path);
            std::fs::create_dir_all(target.parent().expect("parent")).expect("directory");
            std::fs::write(target, content).expect("write the work");
            bundle_work(&api, &workspace, &input, &repo, start, scratch.path()).await;
        }
    }

    let mut result = json!({"schema_version": 1, "status": "succeeded", "summary": "Done.",
        "files": [], "findings": []});
    if let Some(data) = data {
        result["data"] = data;
    }
    api.put(
        "agent-result.json",
        "application/vnd.olympus.agent-result+json",
        result.to_string().into_bytes(),
    )
    .await
    .expect("upload the result");
    api.put(
        &format!("transcript-{}.jsonl", env.attempt_id),
        "application/x-olympus-transcript",
        transcript(&env.model),
    )
    .await
    .expect("upload the transcript");
}

async fn bundle_work(
    api: &HttpAgentApi,
    workspace: &GitJobWorkspace,
    input: &Path,
    repo: &Path,
    start: &str,
    scratch: &Path,
) {
    let out = scratch.join("result.bundle");
    let registry = SecretRegistry::new();
    workspace
        .bundle_result(ResultRequest {
            input_bundle: input,
            tree: repo,
            start,
            message: "agent work",
            registry: &registry,
            out: &out,
        })
        .await
        .expect("bundle the work")
        .expect("the work changed the tree");
    api.put(
        "result.bundle",
        "application/x-git-bundle",
        std::fs::read(&out).expect("read the bundle"),
    )
    .await
    .expect("upload the bundle");
}

fn transcript(model: &str) -> Vec<u8> {
    let message = |id: &str| {
        json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": id,
            "model": model, "usage": {"input_tokens": 100, "output_tokens": 10}}})
    };
    [
        json!({"type": "system", "subtype": "init", "mcp_servers": [], "model": model}),
        message("msg_01"),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "done",
            "usage": {"input_tokens": 100, "output_tokens": 10}}),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect::<String>()
    .into_bytes()
}
