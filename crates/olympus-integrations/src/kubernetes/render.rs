//! The Job and the Secret of one attempt. Values that the inputs do not name are constant.

use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_app::agent_jobs::ports::JobSpec;
use olympus_domain::agent_jobs::{attempt_secret_name, job_name};
use serde_json::{Value, json};

use super::settings::{AgentJobSettings, host_of};

/// `runAsUser`, `runAsGroup` and `fsGroup` of the agent image.
const AGENT_ID: i64 = 10_001;
/// Readable by the owner and the group of the volume: `0440`.
const SECRET_MODE: i64 = 0o440;
const ATTEMPT_DIR: &str = "/var/run/olympus";
const HOME_DIR: &str = "/home/agent";

fn labels(spec: &JobSpec) -> Value {
    json!({
        "app.kubernetes.io/managed-by": "olympus",
        "app.kubernetes.io/name": "olympus-agent",
        "olympus/role": "agent-job",
        "olympus.dev/agent-role": spec.role.map_or("checks", |role| role.as_str()),
        "olympus.dev/attempt-id": spec.attempt_id,
        "olympus.dev/project-id": spec.project_id,
        "olympus.dev/run-id": spec.run_id,
    })
}

pub fn render_job(spec: &JobSpec, settings: &AgentJobSettings) -> Value {
    json!({
        "apiVersion": "batch/v1",
        "kind": "Job",
        "metadata": {
            "name": job_name(spec.attempt_id),
            "namespace": settings.namespace,
            "labels": labels(spec),
            "annotations": {
                "olympus.dev/operation-key": spec.operation_key,
                "olympus.dev/egress-allowlist-revision": spec.egress_revision.to_string(),
            },
        },
        "spec": {
            "completions": 1,
            "parallelism": 1,
            "backoffLimit": 0,
            "activeDeadlineSeconds": spec.active_deadline_seconds,
            "ttlSecondsAfterFinished": settings.job_ttl_seconds,
            "template": {
                "metadata": {"labels": labels(spec)},
                "spec": pod(spec, settings),
            },
        },
    })
}

fn pod(spec: &JobSpec, settings: &AgentJobSettings) -> Value {
    let secret = attempt_secret_name(spec.attempt_id);
    let attempt = secret_volume("attempt", &secret, &["envelope.json", "token"]);
    let mut pod = json!({
        "restartPolicy": "Never",
        "terminationGracePeriodSeconds": 30,
        "automountServiceAccountToken": false,
        "enableServiceLinks": false,
        "priorityClassName": "olympus-agent-job",
        "nodeSelector": {"olympus/agents": "true"},
        "tolerations": [
            {"key": "olympus/agents", "operator": "Equal", "value": "true", "effect": "NoSchedule"},
        ],
        // The pod resolves nothing, so DNS cannot carry data out.
        "dnsPolicy": "None",
        "dnsConfig": {"nameservers": ["127.0.0.1"]},
        "hostAliases": [
            {"ip": settings.api_ip, "hostnames": [host_of(&settings.api_url).unwrap_or_default()]},
        ],
        "securityContext": {
            "runAsNonRoot": true,
            "runAsUser": AGENT_ID,
            "runAsGroup": AGENT_ID,
            "fsGroup": AGENT_ID,
            "seccompProfile": {"type": "RuntimeDefault"},
        },
    });
    if spec.role.is_some() {
        agent_pod(&mut pod, spec, attempt, settings);
    } else {
        check_pod(&mut pod, spec, attempt, settings);
    }
    pod
}

/// The container with the provider credential (`cli`) mounts no workspace, and the one that runs
/// agent-controlled commands (`sandbox`) mounts no Secret.
fn agent_pod(pod: &mut Value, spec: &JobSpec, attempt: Value, settings: &AgentJobSettings) {
    let account = spec.secret_ref.as_deref().unwrap_or_default();
    let image = spec.image.as_deref().unwrap_or(&settings.image);
    pod["volumes"] = json!([
        empty_dir("workspace", "4Gi"),
        empty_dir("exchange", "16Mi"),
        empty_dir("outbox", "64Mi"),
        attempt,
        empty_dir("prepare-tmp", "512Mi"),
        empty_dir("sandbox-home", "256Mi"),
        empty_dir("sandbox-tmp", "512Mi"),
        secret_volume("credentials", account, &["oauth-token"]),
        empty_dir("cli-home", "256Mi"),
        empty_dir("cli-tmp", "512Mi"),
        empty_dir("publish-tmp", "512Mi"),
    ]);
    let attempt = || read_only("attempt", ATTEMPT_DIR);
    let prepare = container(
        "prepare",
        image,
        api_args("prepare", settings),
        vec![
            attempt(),
            mount("workspace", "/work"),
            mount("prepare-tmp", "/tmp"),
        ],
        SMALL,
        settings,
    );
    let mut sandbox = container(
        "sandbox",
        image,
        json!([
            "sandbox",
            "--socket",
            "/exchange/sandbox.sock",
            "--repo",
            "/work/repo"
        ]),
        vec![
            mount("workspace", "/work"),
            mount("exchange", "/exchange"),
            mount("sandbox-home", HOME_DIR),
            mount("sandbox-tmp", "/tmp"),
        ],
        LARGE,
        settings,
    );
    // A sidecar: it runs beside the init containers after it and stops with the pod.
    sandbox["restartPolicy"] = json!("Always");
    let cli = container(
        "cli",
        image,
        api_args("session", settings),
        vec![
            attempt(),
            read_only("credentials", "/credentials"),
            mount("exchange", "/exchange"),
            mount("outbox", "/outbox"),
            mount("cli-home", HOME_DIR),
            mount("cli-tmp", "/tmp"),
        ],
        CLI,
        settings,
    );
    let publish = container(
        "agent",
        image,
        api_args("publish", settings),
        vec![
            attempt(),
            mount("workspace", "/work"),
            mount("outbox", "/outbox"),
            mount("publish-tmp", "/tmp"),
        ],
        SMALL,
        settings,
    );
    pod["initContainers"] = json!([prepare, sandbox, cli]);
    pod["containers"] = json!([publish]);
}

fn check_pod(pod: &mut Value, spec: &JobSpec, attempt: Value, settings: &AgentJobSettings) {
    // A check Job never runs the configured default image.
    let image = spec.image.as_deref().unwrap_or_default();
    let secret = attempt_secret_name(spec.attempt_id);
    // The candidate code runs in `checks`, which gets no token.
    pod["volumes"] = json!([
        empty_dir("workspace", "4Gi"),
        empty_dir("home", "256Mi"),
        empty_dir("tmp", "512Mi"),
        attempt,
        secret_volume("spec", &secret, &["envelope.json"]),
    ]);
    let envelope = format!("{ATTEMPT_DIR}/envelope.json");
    let checks = json!(["checks", "--envelope", envelope]);
    let fetch = api_args("fetch", settings);
    let report = api_args("report", settings);
    pod["initContainers"] = json!([
        container("fetch", image, fetch, mounts("attempt"), LARGE, settings),
        container("checks", image, checks, mounts("spec"), LARGE, settings),
    ]);
    pod["containers"] = json!([container(
        "agent",
        image,
        report,
        mounts("attempt"),
        LARGE,
        settings
    )]);
}

fn empty_dir(name: &str, size: &str) -> Value {
    json!({"name": name, "emptyDir": {"sizeLimit": size}})
}

fn mount(name: &str, path: &str) -> Value {
    json!({"name": name, "mountPath": path})
}

fn read_only(name: &str, path: &str) -> Value {
    json!({"name": name, "mountPath": path, "readOnly": true})
}

/// CPU and memory: the request and the limit of each.
#[derive(Clone, Copy)]
struct Size {
    requests: (&'static str, &'static str),
    limits: (&'static str, &'static str),
}

const LARGE: Size = Size {
    requests: ("500m", "1Gi"),
    limits: ("2", "4Gi"),
};
const CLI: Size = Size {
    requests: ("250m", "512Mi"),
    limits: ("1", "2Gi"),
};
const SMALL: Size = Size {
    requests: ("100m", "256Mi"),
    limits: ("1", "1Gi"),
};

fn api_args(command: &str, settings: &AgentJobSettings) -> Value {
    json!([
        command,
        "--envelope",
        format!("{ATTEMPT_DIR}/envelope.json"),
        "--api-url",
        settings.api_url,
        "--token-file",
        format!("{ATTEMPT_DIR}/token"),
    ])
}

/// The writable volumes of a check Job and the named Secret volume.
fn mounts(secret: &str) -> Vec<Value> {
    vec![
        json!({"name": "workspace", "mountPath": "/work"}),
        json!({"name": "home", "mountPath": HOME_DIR}),
        json!({"name": "tmp", "mountPath": "/tmp"}),
        json!({"name": secret, "mountPath": ATTEMPT_DIR, "readOnly": true}),
    ]
}

fn container(
    name: &str,
    image: &str,
    args: Value,
    mounts: Vec<Value>,
    size: Size,
    settings: &AgentJobSettings,
) -> Value {
    let proxy = format!("http://{}:{}", settings.proxy_ip, settings.proxy_port);
    json!({
        "name": name,
        "image": image,
        "imagePullPolicy": "IfNotPresent",
        "args": args,
        "env": [
            {"name": "HOME", "value": HOME_DIR},
            {"name": "HTTPS_PROXY", "value": proxy},
            {"name": "HTTP_PROXY", "value": proxy},
        ],
        "resources": {
            "requests": {
                "cpu": size.requests.0,
                "memory": size.requests.1,
                "ephemeral-storage": "1Gi",
            },
            "limits": {
                "cpu": size.limits.0,
                "memory": size.limits.1,
                "ephemeral-storage": "5Gi",
            },
        },
        "securityContext": {
            "allowPrivilegeEscalation": false,
            "privileged": false,
            "readOnlyRootFilesystem": true,
            "capabilities": {"drop": ["ALL"]},
        },
        "terminationMessagePath": "/dev/termination-log",
        "terminationMessagePolicy": "File",
        "volumeMounts": mounts,
    })
}

/// A volume with only the named keys of a Secret.
fn secret_volume(name: &str, secret: &str, keys: &[&str]) -> Value {
    let items: Vec<Value> = keys
        .iter()
        .map(|key| json!({"key": key, "path": key}))
        .collect();
    json!({
        "name": name,
        "secret": {"secretName": secret, "defaultMode": SECRET_MODE, "items": items},
    })
}

/// The envelope and the token of an attempt. The Job owns it, so both are deleted together.
pub fn render_attempt_secret(spec: &JobSpec, settings: &AgentJobSettings, job_uid: &str) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Secret",
        "type": "Opaque",
        "immutable": true,
        "metadata": {
            "name": attempt_secret_name(spec.attempt_id),
            "namespace": settings.namespace,
            "labels": labels(spec),
            "ownerReferences": [{
                "apiVersion": "batch/v1",
                "kind": "Job",
                "name": job_name(spec.attempt_id),
                "uid": job_uid,
            }],
        },
        "data": {
            "envelope.json": STANDARD.encode(&spec.envelope),
            "token": STANDARD.encode(&spec.token),
        },
    })
}
