//! The rendered Job against the golden file, the Helios boundary and Pod Security `restricted`,
//! and the settings it is rendered from. No database.

use std::{collections::BTreeSet, net::Ipv4Addr};

use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_app::agent_jobs::ports::JobSpec;
use olympus_domain::{
    agent_jobs::operation_key,
    ids::{AttemptId, ProjectId, RunId},
    workflow::roles::Role,
};
use olympus_integrations::{
    kubernetes::{AgentJobSettings, render_attempt_secret, render_job},
    settings::SettingsError,
};
use serde_json::{Value, json};

use crate::support::{IMAGE, fixture, settings};

const TOKEN: &str = "fake-agent-token-0123456789abcdef";

fn spec(role: Role, attempt_no: i32) -> JobSpec {
    let id = |last: u8| {
        format!("0190a000-0000-7000-8000-00000000000{last}")
            .parse()
            .expect("test id")
    };
    let run = RunId(id(3));
    JobSpec {
        attempt_id: AttemptId(id(1)),
        project_id: ProjectId(id(2)),
        run_id: run,
        role: Some(role),
        image: None,
        operation_key: operation_key(run, "implement", 0, attempt_no),
        secret_ref: Some("olympus-provider-main".to_owned()),
        egress_revision: 1,
        active_deadline_seconds: olympus_domain::agent_jobs::active_deadline_seconds(3_600_000),
        envelope: b"{\"fake\":\"envelope\"}".to_vec(),
        token: TOKEN.to_owned(),
    }
}

fn rendered() -> Value {
    render_job(&spec(Role::Developer, 1), &settings())
}

fn at<'a>(value: &'a Value, pointer: &str) -> &'a Value {
    value
        .pointer(pointer)
        .unwrap_or_else(|| panic!("nothing at {pointer}"))
}

fn items<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    at(value, pointer)
        .as_array()
        .unwrap_or_else(|| panic!("no array at {pointer}"))
}

const POD: &str = "/spec/template/spec";
const CONTAINER: &str = "/spec/template/spec/containers/0";

fn pod(path: &str) -> String {
    format!("{POD}{path}")
}

fn container(path: &str) -> String {
    format!("{CONTAINER}{path}")
}

/// The value after `flag` in the arguments of the container.
fn argument(job: &Value, flag: &str) -> String {
    let args = items(job, &container("/args"));
    let index = args.iter().position(|arg| arg == flag).expect("the flag");
    args[index + 1].as_str().expect("a string").to_owned()
}

fn variable(job: &Value, name: &str) -> String {
    let env = items(job, &container("/env"));
    let entry = env.iter().find(|e| e["name"] == name).expect("a variable");
    entry["value"].as_str().expect("a string").to_owned()
}

#[test]
fn job_equals_the_golden_file() {
    let golden = fixture("golden/job-developer.json");
    assert_eq!(rendered(), golden);

    let mut qa = golden.clone();
    for pointer in ["/metadata", "/spec/template/metadata"] {
        *qa.pointer_mut(pointer).expect("metadata")["labels"]
            .get_mut("olympus.dev/agent-role")
            .expect("the role label") = json!("qa");
    }
    qa["metadata"]["annotations"]["olympus.dev/operation-key"] =
        json!("0190a000-0000-7000-8000-000000000003:implement:0:2");
    assert_eq!(render_job(&spec(Role::Qa, 2), &settings()), qa);

    let uid = "00000000-0000-4000-8000-000000000001";
    let attempt = render_attempt_secret(&spec(Role::Developer, 1), &settings(), uid);
    assert_eq!(attempt["apiVersion"], "v1");
    assert_eq!(attempt["kind"], "Secret");
    assert_eq!(attempt["type"], "Opaque");
    assert_eq!(attempt["immutable"], json!(true));
    let metadata = &attempt["metadata"];
    assert_eq!(
        metadata["name"],
        *at(&golden, &pod("/volumes/3/secret/secretName"))
    );
    assert_eq!(metadata["namespace"], golden["metadata"]["namespace"]);
    assert_eq!(metadata["labels"], golden["metadata"]["labels"]);
    assert_eq!(
        metadata["ownerReferences"],
        json!([{
            "apiVersion": "batch/v1",
            "kind": "Job",
            "name": golden["metadata"]["name"],
            "uid": uid,
        }])
    );
    assert_eq!(
        attempt["data"],
        json!({
            "envelope.json": STANDARD.encode(b"{\"fake\":\"envelope\"}"),
            "token": STANDARD.encode(TOKEN),
        })
    );
    assert!(!rendered().to_string().contains(TOKEN));
}

/// A CPU quantity in thousandths, or a memory quantity in MiB.
fn quantity(value: &Value) -> u64 {
    let value = value.as_str().expect("a quantity");
    let split = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let number: u64 = value[..split].parse().expect("a number");
    match &value[split..] {
        "" => number * 1_000,
        "m" | "Mi" => number,
        "Gi" => number * 1_024,
        unit => panic!("unknown unit {unit}"),
    }
}

#[test]
fn job_matches_the_helios_boundary() {
    let boundary = fixture("boundary.json");
    let job = rendered();
    assert_eq!(job["metadata"]["namespace"], boundary["namespace"]);
    let labels = boundary["pod_labels"].as_object().expect("labels");
    for (label, value) in labels {
        assert_eq!(at(&job, "/spec/template/metadata/labels")[label], *value);
    }
    assert_eq!(
        *at(&job, &pod("/priorityClassName")),
        boundary["priority_class"]
    );
    // Agent Jobs run on the existing node: they ask for no placement of their own.
    for key in ["nodeSelector", "tolerations"] {
        assert!(at(&job, POD).get(key).is_none(), "{key}");
    }
    let proxy_end = format!(":{}", boundary["proxy_port"]);
    for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
        assert!(variable(&job, name).ends_with(&proxy_end), "{name}");
    }
    let api_url = argument(&job, "--api-url");
    let authority = api_url.strip_prefix("http://").expect("an http URL");
    assert_eq!(boundary["api_host"], authority);
    assert!(authority.ends_with(&format!(":{}", boundary["api_port"])));
    let maximum = boundary["container_max"].as_object().expect("limits");
    for each in all_containers(&job) {
        for (resource, most) in maximum {
            let limit = &each["resources"]["limits"][resource];
            assert!(quantity(limit) <= quantity(most), "{resource}");
        }
    }
}

/// Every string of the document.
fn strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => into.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, into)),
        Value::Object(object) => object.values().for_each(|item| strings(item, into)),
        _ => {}
    }
}

#[test]
fn pod_knows_only_the_proxy_and_the_api() {
    let job = rendered();
    let mut all = Vec::new();
    strings(&job, &mut all);
    let addresses: BTreeSet<&str> = all
        .iter()
        .map(String::as_str)
        .filter(|s| s.contains("://") || s.parse::<Ipv4Addr>().is_ok() || s.contains(".svc"))
        .collect();
    assert_eq!(
        addresses,
        BTreeSet::from([
            "10.43.0.50",
            "127.0.0.1",
            "http://10.43.0.51:3128",
            "http://olympus-api.olympus.svc.cluster.local:8081",
            "olympus-api.olympus.svc.cluster.local",
        ])
    );
    assert_eq!(*at(&job, &pod("/enableServiceLinks")), json!(false));
    assert_eq!(*at(&job, &pod("/dnsPolicy")), "None");

    let mut told = Vec::new();
    strings(at(&job, &container("/env")), &mut told);
    strings(at(&job, &container("/args")), &mut told);
    for word in ["postgres", "5432", "DATABASE", "KUBERNETES"] {
        assert!(!told.iter().any(|text| text.contains(word)), "{word}");
    }
    for source in ["envFrom", "command"] {
        assert!(at(&job, CONTAINER).get(source).is_none(), "{source}");
    }
}

/// Whether any object of the document has the key.
fn has_key(value: &Value, key: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| has_key(item, key)),
        Value::Object(object) => {
            object.contains_key(key) || object.values().any(|item| has_key(item, key))
        }
        _ => false,
    }
}

#[test]
fn pod_meets_restricted() {
    let job = rendered();
    for forbidden in [
        "hostNetwork",
        "hostPID",
        "hostIPC",
        "hostPort",
        "hostPath",
        "sysctls",
        "procMount",
        "add",
        "projected",
        "seLinuxOptions",
        "shareProcessNamespace",
        "serviceAccountName",
    ] {
        assert!(!has_key(&job, forbidden), "{forbidden}");
    }
    assert_eq!(items(&job, &pod("/containers")).len(), 1);
    for volume in items(&job, &pod("/volumes")) {
        let volume = volume.as_object().expect("a volume");
        let kinds: Vec<&str> = volume
            .keys()
            .map(String::as_str)
            .filter(|key| *key != "name")
            .collect();
        match kinds[..] {
            ["emptyDir"] => assert!(volume["emptyDir"]["sizeLimit"].is_string()),
            ["secret"] => {}
            _ => panic!("unexpected volume {volume:?}"),
        }
    }
    assert_eq!(
        *at(&job, &pod("/automountServiceAccountToken")),
        json!(false)
    );
    let security = at(&job, &pod("/securityContext"));
    assert_eq!(security["runAsNonRoot"], json!(true));
    assert_eq!(security["runAsUser"], json!(10_001));
    assert_eq!(
        security["seccompProfile"],
        json!({"type": "RuntimeDefault"})
    );
    for each in all_containers(&job) {
        let security = &each["securityContext"];
        assert_eq!(security["allowPrivilegeEscalation"], json!(false));
        assert_eq!(security["privileged"], json!(false));
        assert_eq!(security["readOnlyRootFilesystem"], json!(true));
        assert_eq!(security["capabilities"], json!({"drop": ["ALL"]}));
        assert!(each["resources"]["limits"]["ephemeral-storage"].is_string());
        assert_eq!(each["imagePullPolicy"], "IfNotPresent");
    }
}

fn all_containers(job: &Value) -> Vec<&Value> {
    let init = items(job, &pod("/initContainers"));
    init.iter().chain(items(job, &pod("/containers"))).collect()
}

#[test]
fn agent_job_separates_credential_and_code() {
    let job = rendered();
    let containers = all_containers(&job);
    let layout: Vec<(&str, &str, Vec<&str>)> = containers
        .iter()
        .map(|c| {
            let mounts = c["volumeMounts"].as_array().expect("mounts");
            let mut names: Vec<&str> = mounts
                .iter()
                .map(|m| m["name"].as_str().expect("a name"))
                .collect();
            names.sort_unstable();
            (
                c["name"].as_str().expect("a name"),
                c["args"][0].as_str().expect("a command"),
                names,
            )
        })
        .collect();
    assert_eq!(
        layout,
        [
            (
                "prepare",
                "prepare",
                vec!["attempt", "prepare-tmp", "workspace"]
            ),
            (
                "sandbox",
                "sandbox",
                vec!["exchange", "sandbox-home", "sandbox-tmp", "workspace"]
            ),
            (
                "cli",
                "session",
                vec![
                    "attempt",
                    "cli-home",
                    "cli-tmp",
                    "credentials",
                    "exchange",
                    "outbox"
                ]
            ),
            (
                "agent",
                "publish",
                vec!["attempt", "outbox", "publish-tmp", "workspace"]
            ),
        ]
    );
    assert_eq!(containers[1]["restartPolicy"], "Always");
    for other in [0, 2, 3] {
        assert!(containers[other].get("restartPolicy").is_none());
    }
    for each in &containers {
        assert!(each.get("envFrom").is_none() && each.get("command").is_none());
        for variable in each["env"].as_array().expect("env") {
            assert!(variable.get("valueFrom").is_none(), "{variable}");
            assert_ne!(variable["name"], "ANTHROPIC_BASE_URL");
        }
    }
    for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
        for each in [containers[1], containers[2]] {
            let env = each["env"].as_array().expect("env");
            assert!(env.iter().any(|v| v["name"] == name), "{name}");
        }
    }
    assert_eq!(*at(&job, &pod("/restartPolicy")), "Never");
}

/// A check Job holds no provider credential and keeps its layout.
#[test]
fn check_job_is_unchanged() {
    let job = render_job(&check_spec(), &settings());
    assert_eq!(job, fixture("golden/job-checks.json"));
}

const CHECK_IMAGE: &str = "ghcr.io/heliospersonal/olympus-agent-dotnet@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn check_spec() -> JobSpec {
    JobSpec {
        role: None,
        secret_ref: None,
        image: Some(CHECK_IMAGE.to_owned()),
        active_deadline_seconds: 1_800,
        ..spec(Role::Qa, 1)
    }
}

#[test]
fn check_job_matches_golden() {
    let job = render_job(&check_spec(), &settings());
    assert_eq!(job, fixture("golden/job-checks.json"));
    let text = job.to_string();
    assert!(!text.contains(TOKEN) && !text.contains(IMAGE));

    let volumes = items(&job, &pod("/volumes"));
    assert!(volumes.iter().all(|volume| volume["name"] != "credentials"));
    let mounts_token = |container: &Value| {
        let mounted = container["volumeMounts"].as_array().expect("mounts");
        mounted.iter().any(|mount| mount["name"] == "attempt")
    };
    let init = items(&job, &pod("/initContainers"));
    let main = items(&job, &pod("/containers"));
    assert_eq!(
        [&init[0], &init[1], &main[0]].map(|c| (c["name"].as_str(), mounts_token(c))),
        [
            (Some("fetch"), true),
            (Some("checks"), false),
            (Some("agent"), true)
        ]
    );

    let uid = "00000000-0000-4000-8000-000000000001";
    let secret = render_attempt_secret(&check_spec(), &settings(), uid);
    assert_eq!(secret["data"]["token"], json!(STANDARD.encode(TOKEN)));
}

const REQUIRED: [(&str, &str); 3] = [
    ("OLYMPUS_AGENT_IMAGE", IMAGE),
    ("OLYMPUS_AGENT_API_IP", "10.43.0.50"),
    ("OLYMPUS_AGENT_PROXY_IP", "10.43.0.51"),
];

/// The settings of the required variables with one replaced or added.
fn with(name: &str, value: Option<&str>) -> Result<AgentJobSettings, SettingsError> {
    AgentJobSettings::from_lookup(&|asked| {
        if asked == name {
            return value.map(str::to_owned);
        }
        let known = REQUIRED.iter().find(|(known, _)| *known == asked);
        known.map(|(_, value)| (*value).to_owned())
    })
}

fn refusal(name: &str, value: Option<&str>) -> SettingsError {
    match with(name, value) {
        Ok(_) => panic!("{name}={value:?} is refused"),
        Err(error) => error,
    }
}

#[test]
fn job_settings_rules() {
    let defaults = with("none", None).expect("only the required variables");
    assert_eq!(defaults.namespace, "olympus-agents");
    assert_eq!(defaults.image, IMAGE);
    assert_eq!(defaults.job_ttl_seconds, 3_600);
    assert_eq!(
        defaults.api_url,
        "http://olympus-api.olympus.svc.cluster.local:8080"
    );
    assert_eq!(defaults.api_ip, Ipv4Addr::new(10, 43, 0, 50));
    assert_eq!(defaults.proxy_ip, Ipv4Addr::new(10, 43, 0, 51));
    assert_eq!(defaults.proxy_port, 3_128);

    for (name, _) in REQUIRED {
        assert_eq!(refusal(name, None), SettingsError::Missing(name));
    }

    let digest = "a".repeat(64);
    let image = |rest: &str| format!("ghcr.io/heliospersonal/olympus-agent{rest}");
    let invalid = [
        ("OLYMPUS_AGENT_NAMESPACE", "Olympus_Agents".to_owned()),
        ("OLYMPUS_AGENT_NAMESPACE", "-agents".to_owned()),
        ("OLYMPUS_AGENT_NAMESPACE", "a".repeat(64)),
        ("OLYMPUS_AGENT_IMAGE", image(":latest")),
        ("OLYMPUS_AGENT_IMAGE", image("@sha256:aaaa")),
        (
            "OLYMPUS_AGENT_IMAGE",
            image(&format!("@sha256:{}", "A".repeat(64))),
        ),
        ("OLYMPUS_AGENT_IMAGE", format!("@sha256:{digest}")),
        ("OLYMPUS_AGENT_IMAGE", format!("bad name@sha256:{digest}")),
        ("OLYMPUS_AGENT_JOB_TTL_SECONDS", "59".to_owned()),
        ("OLYMPUS_AGENT_JOB_TTL_SECONDS", "604801".to_owned()),
        ("OLYMPUS_AGENT_JOB_TTL_SECONDS", "1h".to_owned()),
        ("OLYMPUS_AGENT_API_IP", "fd00::1".to_owned()),
        ("OLYMPUS_AGENT_PROXY_IP", "fd00::1".to_owned()),
        ("OLYMPUS_AGENT_PROXY_IP", "10.43.0.256".to_owned()),
        ("OLYMPUS_AGENT_API_URL", "http://api:8080/v1".to_owned()),
        ("OLYMPUS_AGENT_API_URL", "http://api:8080?a=b".to_owned()),
        ("OLYMPUS_AGENT_API_URL", "http://user@api:8080".to_owned()),
        ("OLYMPUS_AGENT_API_URL", "ftp://api:8080".to_owned()),
        ("OLYMPUS_AGENT_API_URL", "api:8080".to_owned()),
        ("OLYMPUS_AGENT_PROXY_PORT", "0".to_owned()),
        ("OLYMPUS_AGENT_PROXY_PORT", "65536".to_owned()),
    ];
    for (name, value) in invalid {
        assert_eq!(
            refusal(name, Some(&value)),
            SettingsError::Invalid(name),
            "{value}"
        );
    }

    for ttl in [60, 604_800] {
        let set = with("OLYMPUS_AGENT_JOB_TTL_SECONDS", Some(&ttl.to_string()));
        assert_eq!(set.expect("a valid TTL").job_ttl_seconds, ttl);
    }
    let set = with("OLYMPUS_AGENT_API_URL", Some("https://api.example"));
    assert_eq!(
        set.expect("the port is optional").api_url,
        "https://api.example"
    );
}
