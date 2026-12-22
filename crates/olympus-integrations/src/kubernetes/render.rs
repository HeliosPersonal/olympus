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
        "olympus.dev/agent-role": spec.role.as_str(),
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
    json!({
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
        "containers": [container(settings)],
        "volumes": [
            {"name": "workspace", "emptyDir": {"sizeLimit": "4Gi"}},
            {"name": "home", "emptyDir": {"sizeLimit": "256Mi"}},
            {"name": "tmp", "emptyDir": {"sizeLimit": "512Mi"}},
            secret_volume(
                "attempt",
                &attempt_secret_name(spec.attempt_id),
                &["envelope.json", "token"],
            ),
            secret_volume("credentials", &spec.secret_ref, &["oauth-token"]),
        ],
    })
}

fn container(settings: &AgentJobSettings) -> Value {
    let proxy = format!("http://{}:{}", settings.proxy_ip, settings.proxy_port);
    json!({
        "name": "agent",
        "image": settings.image,
        "imagePullPolicy": "IfNotPresent",
        "args": [
            "run",
            "--envelope", format!("{ATTEMPT_DIR}/envelope.json"),
            "--api-url", settings.api_url,
            "--token-file", format!("{ATTEMPT_DIR}/token"),
        ],
        "env": [
            {"name": "HOME", "value": HOME_DIR},
            {"name": "HTTPS_PROXY", "value": proxy},
            {"name": "HTTP_PROXY", "value": proxy},
        ],
        "resources": {
            "requests": {"cpu": "500m", "memory": "1Gi", "ephemeral-storage": "1Gi"},
            "limits": {"cpu": "2", "memory": "4Gi", "ephemeral-storage": "5Gi"},
        },
        "securityContext": {
            "allowPrivilegeEscalation": false,
            "privileged": false,
            "readOnlyRootFilesystem": true,
            "capabilities": {"drop": ["ALL"]},
        },
        "terminationMessagePath": "/dev/termination-log",
        "terminationMessagePolicy": "File",
        "volumeMounts": [
            {"name": "workspace", "mountPath": "/work"},
            {"name": "home", "mountPath": HOME_DIR},
            {"name": "tmp", "mountPath": "/tmp"},
            {"name": "attempt", "mountPath": ATTEMPT_DIR, "readOnly": true},
            {"name": "credentials", "mountPath": "/credentials", "readOnly": true},
        ],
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
