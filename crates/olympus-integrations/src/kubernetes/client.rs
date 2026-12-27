//! One request to the Kubernetes API and what its answer means.

use std::{path::PathBuf, time::Duration};

use olympus_app::agent_jobs::ports::ClusterError;
use reqwest::{Certificate, Client, Method, redirect::Policy};
use serde_json::Value;

const SERVICE_ACCOUNT: &str = "/var/run/secrets/kubernetes.io/serviceaccount";
const CONNECT_LIMIT: Duration = Duration::from_secs(10);
const TOTAL_LIMIT: Duration = Duration::from_secs(30);
const MAX_REASON_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterConnection {
    pub base_url: String,
    /// Read for every request, because Kubernetes rotates it.
    pub token_file: PathBuf,
    /// When set, the only authority that is trusted.
    pub ca_file: Option<PathBuf>,
}

impl ClusterConnection {
    /// The connection of a pod with a service account.
    pub fn in_cluster() -> Self {
        let dir = PathBuf::from(SERVICE_ACCOUNT);
        Self {
            base_url: "https://kubernetes.default.svc".to_owned(),
            token_file: dir.join("token"),
            ca_file: Some(dir.join("ca.crt")),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ClusterSetupError {
    #[error("invalid OLYMPUS_AGENT_NAMESPACE")]
    InvalidNamespace,
    #[error("invalid {0}")]
    InvalidFixture(&'static str),
    #[error("cluster connection: {0}")]
    Io(#[from] std::io::Error),
    #[error("cluster client: {0}")]
    Client(#[from] reqwest::Error),
}

/// Why no usable answer came. Holds nothing that was sent or received.
#[derive(Debug, thiserror::Error)]
pub(super) enum NoAnswer {
    #[error("the token file is not readable: {0}")]
    Token(std::io::Error),
    #[error("no answer: {0}")]
    Transport(reqwest::Error),
    #[error("status {0}")]
    Status(u16),
    #[error("the {0} in the answer is not readable")]
    Unreadable(&'static str),
}

pub(super) fn unavailable(why: NoAnswer) -> ClusterError {
    ClusterError::Unavailable(Box::new(why))
}

/// What the API said to a request that it understood.
pub(super) enum Reply {
    Done(Value),
    Refused {
        status: u16,
        reason: String,
        over_quota: bool,
    },
}

pub(super) struct KubeClient {
    http: Client,
    connection: ClusterConnection,
    #[cfg(feature = "delivery-fixture-dispatch")]
    fixture: bool,
}

impl KubeClient {
    pub(super) fn new(connection: ClusterConnection) -> Result<Self, ClusterSetupError> {
        let mut builder = Client::builder()
            .no_proxy()
            // A redirect could take the token elsewhere.
            .redirect(Policy::none())
            .connect_timeout(CONNECT_LIMIT)
            .timeout(TOTAL_LIMIT);
        if let Some(file) = &connection.ca_file {
            builder = builder.tls_built_in_root_certs(false);
            for authority in Certificate::from_pem_bundle(&std::fs::read(file)?)? {
                builder = builder.add_root_certificate(authority);
            }
        }
        Ok(Self {
            http: builder.build()?,
            connection,
            #[cfg(feature = "delivery-fixture-dispatch")]
            fixture: false,
        })
    }

    #[cfg(feature = "delivery-fixture-dispatch")]
    pub(super) fn fixture(connection: ClusterConnection) -> Result<Self, ClusterSetupError> {
        let mut client = Self::new(connection)?;
        client.fixture = true;
        Ok(client)
    }

    #[cfg(feature = "delivery-fixture-dispatch")]
    pub(super) async fn fixture_handshake(&self) -> Result<(), ClusterError> {
        let response = self
            .http
            .get(format!(
                "{}/olympus-fixture-cluster",
                self.connection.base_url
            ))
            .send()
            .await
            .map_err(|error| unavailable(NoAnswer::Transport(error)))?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(unavailable(NoAnswer::Status(response.status().as_u16())));
        }
        let body = response
            .bytes()
            .await
            .map_err(|error| unavailable(NoAnswer::Transport(error)))?;
        if body.as_ref() != b"olympus-fixture-cluster-v1" {
            return Err(unavailable(NoAnswer::Unreadable("handshake")));
        }
        Ok(())
    }

    pub(super) async fn send(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Result<Reply, ClusterError> {
        #[cfg(feature = "delivery-fixture-dispatch")]
        let token = if self.fixture {
            "olympus-fixture-kube-token".to_owned()
        } else {
            tokio::fs::read_to_string(&self.connection.token_file)
                .await
                .map_err(|error| unavailable(NoAnswer::Token(error)))?
        };
        #[cfg(not(feature = "delivery-fixture-dispatch"))]
        let token = tokio::fs::read_to_string(&self.connection.token_file)
            .await
            .map_err(|error| unavailable(NoAnswer::Token(error)))?;
        let url = format!("{}{path}", self.connection.base_url);
        let mut request = self
            .http
            .request(method, url)
            .query(query)
            .bearer_auth(token.trim());
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|error| unavailable(NoAnswer::Transport(error)))?;
        let status = response.status();
        if status.is_server_error() || status.as_u16() == 429 {
            return Err(unavailable(NoAnswer::Status(status.as_u16())));
        }
        let answer = response.bytes().await;
        if status.is_success() {
            let body = answer.map_err(|error| unavailable(NoAnswer::Transport(error)))?;
            return serde_json::from_slice(&body)
                .map(Reply::Done)
                .map_err(|_| unavailable(NoAnswer::Unreadable("body")));
        }
        // The message is only looked into: it may repeat what was sent.
        let body: Value = answer
            .ok()
            .and_then(|body| serde_json::from_slice(&body).ok())
            .unwrap_or_default();
        let message = body["message"].as_str().unwrap_or_default();
        Ok(Reply::Refused {
            status: status.as_u16(),
            reason: reason(&body),
            over_quota: status.as_u16() == 403 && message.contains("exceeded quota"),
        })
    }
}

/// `Status.reason`, one word such as `Forbidden`.
fn reason(status: &Value) -> String {
    status["reason"]
        .as_str()
        .filter(|word| {
            word.len() <= MAX_REASON_CHARS && word.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .unwrap_or("Unknown")
        .to_owned()
}
