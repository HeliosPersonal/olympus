//! The few Kubernetes REST calls that `KubeJobCluster` uses, served from memory.

use std::sync::{Arc, Mutex, MutexGuard};

mod server;

use server::{Cluster, Failure, answer, pod_of, timestamp};

use crate::ManualClock;
use axum::Router;
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Duration;
use olympus_domain::clock::Clock;
use serde_json::{Value, json};

pub const ORCHESTRATOR_TOKEN: &str = "olympus-fixture-kube-token";

/// The decoded value of `key` in a stored Secret.
pub fn secret_data(secret: &Value, key: &str) -> Vec<u8> {
    STANDARD
        .decode(secret["data"][key].as_str().expect("secret data"))
        .expect("base64")
}

/// One answered request, with the raw body it sent.
#[derive(Debug, Clone)]
pub struct Call {
    pub method: String,
    /// Without the query.
    pub path: String,
    pub status: u16,
    pub body: String,
}

impl Call {
    pub fn is(&self, method: &str, path_end: &str) -> bool {
        self.method == method && self.path.ends_with(path_end)
    }
}

/// How the answer to a stored Job is lost.
#[derive(Debug, Clone, Copy)]
pub enum Lost {
    /// An empty 504.
    GatewayTimeout,
    /// A 201 whose body breaks off.
    Truncated,
}

/// Response controlled by the process fixture for its first identity check.
#[derive(Debug, Clone, Default)]
pub enum Handshake {
    #[default]
    Valid,
    WrongBody,
    Missing,
    Redirect(String),
}

pub(crate) struct Shared {
    clock: Arc<ManualClock>,
    cluster: Mutex<Cluster>,
}

impl Shared {
    fn cluster(&self) -> MutexGuard<'_, Cluster> {
        self.cluster.lock().expect("the fake cluster never panics")
    }
}

/// The server stops when this is dropped.
pub struct FakeCluster {
    shared: Arc<Shared>,
    base_url: String,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for FakeCluster {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl FakeCluster {
    pub async fn start(clock: Arc<ManualClock>) -> Self {
        let shared = Arc::new(Shared {
            clock,
            cluster: Mutex::default(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind the fake cluster");
        let address = listener.local_addr().expect("local address");
        let router = Router::new().fallback(answer).with_state(shared.clone());
        // reason: the server task is aborted when the FakeCluster drops
        #[allow(clippy::disallowed_methods)]
        let server = tokio::spawn(async move {
            axum::serve(listener, router)
                .await
                .expect("serve the fake cluster");
        });
        Self {
            shared,
            base_url: format!("http://{address}"),
            server,
        }
    }

    /// Literal-loopback address for the fixture-only executable.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn set_handshake(&self, handshake: Handshake) {
        self.shared.cluster().handshake = handshake;
    }

    pub fn clear_calls(&self) {
        self.shared.cluster().calls.clear();
    }

    pub fn calls(&self) -> Vec<Call> {
        self.shared.cluster().calls.clone()
    }

    pub fn jobs(&self) -> Vec<Value> {
        let cluster = self.shared.cluster();
        cluster.jobs.iter().map(|job| job.body.clone()).collect()
    }

    pub fn job_names(&self) -> Vec<String> {
        let cluster = self.shared.cluster();
        cluster
            .jobs
            .iter()
            .map(|job| job.name().to_owned())
            .collect()
    }

    pub fn secrets(&self) -> Vec<Value> {
        self.shared.cluster().secrets.clone()
    }

    /// Stores the next `times` Jobs but loses the answers.
    pub fn lose_create(&self, times: usize, lost: Lost) {
        self.shared.cluster().lose = Some((times, lost));
    }

    pub fn refuse_jobs_over(&self, count: usize) {
        self.shared.cluster().job_quota = Some(count);
    }

    /// Answers the next `times` calls of `method` on a path with `path_part` with `status`.
    /// The message repeats what the request sent, decoded too.
    pub fn fail(&self, method: &str, path_part: &str, status: u16, times: usize) {
        self.shared.cluster().failures.push(Failure {
            method: method.to_owned(),
            path_part: path_part.to_owned(),
            status,
            times,
            location: None,
        });
    }

    /// Redirect every matching request, to check that clients never follow later redirects.
    pub fn redirect(&self, method: &str, path_part: &str, target: &str) {
        self.shared.cluster().failures.push(Failure {
            method: method.to_owned(),
            path_part: path_part.to_owned(),
            status: 302,
            times: usize::MAX,
            location: Some(target.to_owned()),
        });
    }

    /// Puts a stored Job into the state of an outcome fixture.
    pub fn apply(&self, name: &str, outcome: &Value) {
        let now = self.shared.clock.now();
        let mut cluster = self.shared.cluster();
        let Some(at) = cluster.jobs.iter().position(|job| job.name() == name) else {
            panic!("no Job {name}");
        };
        let Some(pods) = outcome["pods"].as_array() else {
            cluster.jobs.remove(at);
            return;
        };
        let created = |age: &Value| timestamp(now - Duration::seconds(age.as_i64().expect("age")));
        let job = &mut cluster.jobs[at];
        job.body["metadata"]["creationTimestamp"] = created(&outcome["job_age_seconds"]);
        job.body["status"] = outcome["job_status"].clone();
        job.pods = pods
            .iter()
            .enumerate()
            .map(|(index, pod)| {
                let mut value = pod_of(name, index, &created(&pod["age_seconds"]));
                value["status"] = pod["status"].clone();
                value
            })
            .collect();
    }

    /// A deleted Job is still served `reads` more times.
    pub fn linger(&self, reads: usize) {
        self.shared.cluster().linger = reads;
    }

    /// Stores a Job that Olympus did not create.
    pub fn put_job(&self, name: &str, labels: &Value) {
        let now = self.shared.clock.now();
        let body = json!({
            "apiVersion": "batch/v1",
            "kind": "Job",
            "metadata": {"name": name, "namespace": "olympus-agents", "labels": labels},
        });
        self.shared.cluster().store(body, now);
    }
}

#[cfg(test)]
mod tests {
    use super::{FakeCluster, Handshake, ORCHESTRATOR_TOKEN};
    use crate::ManualClock;
    use std::sync::Arc;

    #[tokio::test]
    async fn handshake_and_cluster_calls_are_recorded_in_order() {
        let cluster =
            FakeCluster::start(Arc::new(ManualClock::new(chrono::DateTime::UNIX_EPOCH))).await;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("fixture");
        let marker = client
            .get(format!("{}/olympus-fixture-cluster", cluster.base_url()))
            .send()
            .await
            .expect("fixture");
        assert_eq!(marker.status(), 200);
        assert_eq!(
            marker.text().await.expect("fixture"),
            "olympus-fixture-cluster-v1"
        );
        let jobs = client
            .get(format!(
                "{}/apis/batch/v1/namespaces/olympus-agents/jobs",
                cluster.base_url()
            ))
            .bearer_auth(ORCHESTRATOR_TOKEN)
            .query(&[("labelSelector", "fixture=test")])
            .send()
            .await
            .expect("fixture");
        assert_eq!(jobs.status(), 200);
        let calls = cluster.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].path, "/olympus-fixture-cluster");
        assert!(calls[1].is("GET", "/jobs"));
        cluster.set_handshake(Handshake::Redirect("http://127.0.0.1:1/".into()));
        let redirect = client
            .get(format!("{}/olympus-fixture-cluster", cluster.base_url()))
            .send()
            .await
            .expect("fixture");
        assert_eq!(redirect.status(), 302);
        assert_eq!(redirect.headers()["location"], "http://127.0.0.1:1/");
        cluster.redirect("GET", "/jobs", "http://127.0.0.1:1/later");
        let later = client
            .get(format!(
                "{}/apis/batch/v1/namespaces/olympus-agents/jobs",
                cluster.base_url()
            ))
            .bearer_auth(ORCHESTRATOR_TOKEN)
            .send()
            .await
            .expect("fixture");
        assert_eq!(later.status(), 302);
        assert_eq!(later.headers()["location"], "http://127.0.0.1:1/later");
    }
}
