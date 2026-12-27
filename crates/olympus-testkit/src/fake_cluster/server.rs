//! The stored objects and the REST verbs of the fake cluster.

use std::{collections::HashMap, sync::Arc};

use axum::{
    body::{Body, Bytes},
    extract::{Query, Request, State},
    http::{Method, StatusCode, header},
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, SecondsFormat, Utc};
use olympus_domain::clock::Clock;
use serde_json::{Value, json};

use super::{Call, Handshake, Lost, ORCHESTRATOR_TOKEN, Shared};

const JOBS: &str = "/apis/batch/v1/namespaces/olympus-agents/jobs";
const PODS: &str = "/api/v1/namespaces/olympus-agents/pods";
const SECRETS: &str = "/api/v1/namespaces/olympus-agents/secrets";
const JOB_NAME_LABEL: &str = "batch.kubernetes.io/job-name";

pub(super) struct StoredJob {
    pub(super) body: Value,
    pub(super) pods: Vec<Value>,
    /// Set once deleted: how many more reads still see it.
    pub(super) lingers: Option<usize>,
}

impl StoredJob {
    pub(super) fn text(&self, pointer: &str) -> &str {
        self.body
            .pointer(pointer)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub(super) fn name(&self) -> &str {
        self.text("/metadata/name")
    }
}

pub(super) struct Failure {
    pub(super) method: String,
    pub(super) path_part: String,
    pub(super) status: u16,
    pub(super) times: usize,
    pub(super) location: Option<String>,
}

#[derive(Default)]
pub(super) struct Cluster {
    pub(super) uid: u64,
    pub(super) jobs: Vec<StoredJob>,
    pub(super) secrets: Vec<Value>,
    pub(super) calls: Vec<Call>,
    pub(super) lose: Option<(usize, Lost)>,
    pub(super) job_quota: Option<usize>,
    pub(super) failures: Vec<Failure>,
    pub(super) linger: usize,
    pub(super) handshake: Handshake,
}

pub(super) fn timestamp(at: DateTime<Utc>) -> Value {
    Value::String(at.to_rfc3339_opts(SecondsFormat::Secs, true))
}

pub(super) fn pod_of(job: &str, index: usize, created: &Value) -> Value {
    json!({
        "metadata": {
            "name": format!("{job}-pod{index}"),
            "namespace": "olympus-agents",
            "labels": {JOB_NAME_LABEL: job},
            "creationTimestamp": created,
        },
        "status": {
            "phase": "Running",
            "containerStatuses": [
                {"name": "agent", "state": {"running": {"startedAt": created}}},
            ],
        },
    })
}

/// The status and body of an answer, or how a stored Job's answer is lost.
enum Answer {
    Json(u16, Value),
    Redirect(String),
    Lose(Lost),
}

fn status(code: u16, reason: &str, message: &str) -> Answer {
    let body = json!({
        "kind": "Status",
        "apiVersion": "v1",
        "status": "Failure",
        "message": message,
        "reason": reason,
        "code": code,
    });
    Answer::Json(code, body)
}

fn not_found(name: &str) -> Answer {
    status(404, "NotFound", &format!("\"{name}\" not found"))
}

impl Cluster {
    /// Stores the Job with one running pod and returns it as the API would.
    pub(super) fn store(&mut self, mut body: Value, now: DateTime<Utc>) -> Value {
        self.uid += 1;
        let created = timestamp(now);
        body["metadata"]["uid"] = json!(format!("00000000-0000-4000-8000-{:012}", self.uid));
        body["metadata"]["creationTimestamp"] = created.clone();
        body["status"] = json!({"active": 1});
        let name = body["metadata"]["name"].as_str().expect("a Job name");
        self.jobs.push(StoredJob {
            pods: vec![pod_of(name, 0, &created)],
            body: body.clone(),
            lingers: None,
        });
        body
    }

    /// Reads a Job, which uses up one read of a deleted one.
    fn read(&mut self, name: &str) -> Option<Value> {
        let at = self.jobs.iter().position(|job| job.name() == name)?;
        let body = self.jobs[at].body.clone();
        self.age(at);
        Some(body)
    }

    fn age(&mut self, at: usize) {
        if let Some(left) = &mut self.jobs[at].lingers {
            *left -= 1;
            if *left == 0 {
                self.jobs.remove(at);
            }
        }
    }

    fn create_job(&mut self, body: Value, now: DateTime<Utc>) -> Answer {
        let name = body["metadata"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if self.jobs.iter().any(|job| job.name() == name) {
            return status(
                409,
                "AlreadyExists",
                &format!("jobs.batch \"{name}\" already exists"),
            );
        }
        if self.job_quota.is_some_and(|quota| self.jobs.len() >= quota) {
            let quota = self.job_quota.unwrap_or_default();
            let message = format!(
                "jobs.batch \"{name}\" is forbidden: exceeded quota: olympus-agents, requested: \
                 count/jobs.batch=1, used: count/jobs.batch={quota}, limited: \
                 count/jobs.batch={quota}"
            );
            return status(403, "Forbidden", &message);
        }
        let stored = self.store(body, now);
        match &mut self.lose {
            Some((times, lost)) if *times > 0 => {
                *times -= 1;
                Answer::Lose(*lost)
            }
            _ => Answer::Json(201, stored),
        }
    }

    fn create_secret(&mut self, body: Value) -> Answer {
        let name = &body["metadata"]["name"];
        if self.secrets.iter().any(|s| s["metadata"]["name"] == *name) {
            return status(409, "AlreadyExists", "secrets already exists");
        }
        self.secrets.push(body.clone());
        Answer::Json(201, body)
    }

    fn delete_job(&mut self, name: &str, body: &Value) -> Answer {
        if body["propagationPolicy"] != "Foreground" || body["kind"] != "DeleteOptions" {
            return status(400, "BadRequest", "the pods must go with the Job");
        }
        let Some(at) = self.jobs.iter().position(|job| job.name() == name) else {
            return not_found(name);
        };
        let uid = self.jobs[at].text("/metadata/uid").to_owned();
        self.secrets
            .retain(|secret| secret["metadata"]["ownerReferences"][0]["uid"] != uid.as_str());
        let mut deleted = self.jobs[at].body.clone();
        if self.linger == 0 {
            self.jobs.remove(at);
        } else if self.jobs[at].lingers.is_none() {
            self.jobs[at].pods.clear();
            self.jobs[at].lingers = Some(self.linger);
        }
        deleted["metadata"]["deletionTimestamp"] = json!("2026-12-14T10:00:00Z");
        Answer::Json(200, deleted)
    }

    fn list_jobs(&mut self, selector: Option<&String>) -> Answer {
        let Some((label, value)) = selector.and_then(|selector| selector.split_once('=')) else {
            return status(400, "BadRequest", "a label selector is required");
        };
        let named: Vec<String> = self
            .jobs
            .iter()
            .filter(|job| job.body["metadata"]["labels"][label] == value)
            .map(|job| job.name().to_owned())
            .collect();
        let items: Vec<Value> = named.iter().filter_map(|name| self.read(name)).collect();
        Answer::Json(
            200,
            json!({"kind": "JobList", "apiVersion": "batch/v1", "metadata": {}, "items": items}),
        )
    }

    fn list_pods(&self, selector: Option<&String>) -> Answer {
        let Some((JOB_NAME_LABEL, name)) = selector.and_then(|selector| selector.split_once('='))
        else {
            return status(400, "BadRequest", "pods are read by their Job");
        };
        let job = self.jobs.iter().find(|job| job.name() == name);
        let items = job.map(|job| job.pods.clone()).unwrap_or_default();
        Answer::Json(
            200,
            json!({"kind": "PodList", "apiVersion": "v1", "metadata": {}, "items": items}),
        )
    }

    fn injected(&mut self, method: &Method, path: &str, body: &str) -> Option<Answer> {
        let failure = self.failures.iter_mut().find(|failure| {
            failure.times > 0
                && failure.method == method.as_str()
                && path.contains(&failure.path_part)
        })?;
        failure.times -= 1;
        if let Some(target) = &failure.location {
            return Some(Answer::Redirect(target.clone()));
        }
        let reason = match failure.status {
            404 => "NotFound",
            // Not `AlreadyExists`: the write lost against another one.
            409 => "Conflict",
            422 => "Invalid",
            503 => "ServiceUnavailable",
            _ => "InternalError",
        };
        let sent: Value = serde_json::from_str(body).unwrap_or_default();
        let token = sent["data"]["token"]
            .as_str()
            .and_then(|token| STANDARD.decode(token).ok())
            .map(|token| String::from_utf8_lossy(&token).into_owned())
            .unwrap_or_default();
        Some(status(
            failure.status,
            reason,
            &format!("injected: {token} {body}"),
        ))
    }

    fn route(
        &mut self,
        method: &Method,
        path: &str,
        query: &HashMap<String, String>,
        body: &str,
        now: DateTime<Utc>,
    ) -> Answer {
        if let Some(answer) = self.injected(method, path, body) {
            return answer;
        }
        let sent: Value = serde_json::from_str(body).unwrap_or_default();
        let creates = *method == Method::POST;
        if creates && query.get("fieldValidation").map(String::as_str) != Some("Strict") {
            return status(400, "BadRequest", "fieldValidation=Strict is required");
        }
        let selector = query.get("labelSelector");
        let job = path.strip_prefix(JOBS).and_then(|p| p.strip_prefix('/'));
        match (method.as_str(), path, job) {
            ("POST", JOBS, _) => self.create_job(sent, now),
            ("POST", SECRETS, _) => self.create_secret(sent),
            ("GET", JOBS, _) => self.list_jobs(selector),
            ("GET", PODS, _) => self.list_pods(selector),
            ("GET", _, Some(name)) => match self.read(name) {
                Some(body) => Answer::Json(200, body),
                None => not_found(name),
            },
            ("DELETE", _, Some(name)) => self.delete_job(name, &sent),
            _ => status(403, "Forbidden", "the orchestrator has no such permission"),
        }
    }
}

pub(super) async fn answer(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 4 << 20).await;
    let body = String::from_utf8_lossy(&body.expect("read the request")).into_owned();
    let path = parts.uri.path().to_owned();
    let Query(query) = Query::<HashMap<String, String>>::try_from_uri(&parts.uri)
        .expect("the query is well formed");
    // T14 fixture protocol: GET /olympus-fixture-cluster returns the exact marker.
    // Record the request so tests can prove the handshake precedes all Job calls.
    if parts.method == Method::GET && path == "/olympus-fixture-cluster" {
        let mut cluster = shared.cluster();
        let (code, response, location) = match &cluster.handshake {
            Handshake::Valid => (200, "olympus-fixture-cluster-v1", None),
            Handshake::WrongBody => (200, "wrong-fixture", None),
            Handshake::Missing => (404, "not found", None),
            Handshake::Redirect(target) => (302, "", Some(target.clone())),
        };
        cluster.calls.push(Call {
            method: parts.method.to_string(),
            path,
            status: code,
            body,
        });
        let mut builder = Response::builder().status(code);
        if let Some(target) = location {
            builder = builder.header(header::LOCATION, target);
        }
        return builder
            .body(Body::from(response))
            .expect("handshake response");
    }
    let allowed = parts
        .headers
        .get(header::AUTHORIZATION)
        .is_some_and(|value| value == format!("Bearer {ORCHESTRATOR_TOKEN}").as_str());
    let now = shared.clock.now();
    let mut cluster = shared.cluster();
    let answer = if allowed {
        cluster.route(&parts.method, &path, &query, &body, now)
    } else {
        status(403, "Forbidden", "forbidden: unknown bearer token")
    };
    let (code, content, location) = match answer {
        Answer::Json(code, body) => (code, Body::from(body.to_string()), None),
        Answer::Redirect(target) => (302, Body::empty(), Some(target)),
        Answer::Lose(Lost::GatewayTimeout) => (504, Body::empty(), None),
        Answer::Lose(Lost::Truncated) => {
            let parts = [
                Ok(Bytes::from_static(b"{\"kind\":\"Job\",")),
                Err(std::io::Error::other("the connection broke")),
            ];
            (201, Body::from_stream(futures::stream::iter(parts)), None)
        }
    };
    cluster.calls.push(Call {
        method: parts.method.to_string(),
        path,
        status: code,
        body,
    });
    let mut response = Response::builder()
        .status(StatusCode::from_u16(code).expect("a valid status"))
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(target) = location {
        response = response.header(header::LOCATION, target);
    }
    response.body(content).expect("a valid response")
}
