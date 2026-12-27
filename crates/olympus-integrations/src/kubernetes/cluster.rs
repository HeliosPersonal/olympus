//! [`JobCluster`] on the Kubernetes API.

use async_trait::async_trait;
use olympus_app::agent_jobs::ports::{ClusterError, JobCluster, JobSpec};
use olympus_domain::agent_jobs::{JobObservation, job_name};
use reqwest::Method;
use serde_json::{Value, json};

use super::{
    client::{ClusterConnection, ClusterSetupError, KubeClient, NoAnswer, Reply, unavailable},
    observe::job_observation,
    render::{render_attempt_secret, render_job},
    settings::AgentJobSettings,
};

const STRICT: (&str, &str) = ("fieldValidation", "Strict");
const MANAGED: (&str, &str) = ("labelSelector", "app.kubernetes.io/managed-by=olympus");

/// Needs `get`, `list`, `create` and `delete` on Jobs, `list` on pods and `create` on Secrets.
pub struct KubeJobCluster {
    client: KubeClient,
    namespace: String,
    settings: Option<AgentJobSettings>,
    #[cfg(feature = "delivery-fixture-dispatch")]
    fixture: Option<tokio::sync::OnceCell<()>>,
}

enum Created {
    New(Value),
    Exists,
}

fn unreadable(what: &'static str) -> ClusterError {
    unavailable(NoAnswer::Unreadable(what))
}

impl KubeJobCluster {
    pub fn new(
        connection: ClusterConnection,
        settings: AgentJobSettings,
    ) -> Result<Self, ClusterSetupError> {
        Ok(Self {
            client: KubeClient::new(connection)?,
            namespace: settings.namespace.clone(),
            settings: Some(settings),
            #[cfg(feature = "delivery-fixture-dispatch")]
            fixture: None,
        })
    }

    /// A cluster client that can only inspect and remove Jobs.
    pub fn for_reaping(
        connection: ClusterConnection,
        namespace: String,
    ) -> Result<Self, ClusterSetupError> {
        if !olympus_domain::agent_jobs::is_namespace(&namespace) {
            return Err(ClusterSetupError::InvalidNamespace);
        }
        Ok(Self {
            client: KubeClient::new(connection)?,
            namespace,
            settings: None,
            #[cfg(feature = "delivery-fixture-dispatch")]
            fixture: None,
        })
    }

    /// Fixture transport accepts only the synthetic token and a literal loopback host.
    #[cfg(feature = "delivery-fixture-dispatch")]
    pub fn fixture(
        connection: ClusterConnection,
        settings: AgentJobSettings,
    ) -> Result<Self, ClusterSetupError> {
        let url = reqwest::Url::parse(&connection.base_url)
            .map_err(|_| ClusterSetupError::InvalidFixture("OLYMPUS_FIXTURE_KUBE_URL"))?;
        let valid = url.scheme() == "http"
            && url
                .host_str()
                .and_then(|host| host.parse::<std::net::IpAddr>().ok())
                .is_some_and(|ip| ip.is_loopback())
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path() == "/"
            && connection.ca_file.is_none();
        if !valid {
            return Err(ClusterSetupError::InvalidFixture(
                "OLYMPUS_FIXTURE_KUBE_URL",
            ));
        }
        if std::fs::read(&connection.token_file).ok().as_deref()
            != Some(b"olympus-fixture-kube-token")
        {
            return Err(ClusterSetupError::InvalidFixture(
                "OLYMPUS_FIXTURE_KUBE_TOKEN_FILE",
            ));
        }
        Ok(Self {
            client: KubeClient::fixture(connection)?,
            namespace: settings.namespace.clone(),
            settings: Some(settings),
            fixture: Some(tokio::sync::OnceCell::new()),
        })
    }

    #[cfg(feature = "delivery-fixture-dispatch")]
    async fn handshake(&self) -> Result<(), ClusterError> {
        if let Some(cell) = &self.fixture {
            cell.get_or_try_init(|| self.client.fixture_handshake())
                .await?;
        }
        Ok(())
    }

    fn jobs(&self) -> String {
        format!("/apis/batch/v1/namespaces/{}/jobs", self.namespace)
    }

    /// A resource of the core API.
    fn core(&self, resource: &str) -> String {
        format!("/api/v1/namespaces/{}/{resource}", self.namespace)
    }

    async fn job(&self, name: &str) -> Result<Option<Value>, ClusterError> {
        let path = format!("{}/{name}", self.jobs());
        match self.client.send(Method::GET, &path, &[], None).await? {
            Reply::Done(job) => Ok(Some(job)),
            Reply::Refused { status: 404, .. } => Ok(None),
            Reply::Refused { status, reason, .. } => Err(ClusterError::Rejected { status, reason }),
        }
    }

    async fn list(&self, path: &str, selector: (&str, &str)) -> Result<Value, ClusterError> {
        match self
            .client
            .send(Method::GET, path, &[selector], None)
            .await?
        {
            Reply::Done(list) => Ok(list),
            Reply::Refused { status, reason, .. } => Err(ClusterError::Rejected { status, reason }),
        }
    }

    async fn post(&self, path: &str, object: &Value) -> Result<Created, ClusterError> {
        let query = [STRICT];
        match self
            .client
            .send(Method::POST, path, &query, Some(object))
            .await?
        {
            Reply::Done(created) => Ok(Created::New(created)),
            Reply::Refused {
                status: 409,
                reason,
                ..
            } => {
                if reason == "AlreadyExists" {
                    Ok(Created::Exists)
                } else {
                    // The write lost against another one and says nothing about the object.
                    Err(unavailable(NoAnswer::Status(409)))
                }
            }
            Reply::Refused {
                over_quota: true, ..
            } => Err(ClusterError::Quota),
            Reply::Refused { status, reason, .. } => Err(ClusterError::Rejected { status, reason }),
        }
    }

    /// The Job of the attempt, created only when it does not exist.
    async fn job_of(
        &self,
        spec: &JobSpec,
        settings: &AgentJobSettings,
    ) -> Result<Value, ClusterError> {
        let name = job_name(spec.attempt_id);
        if let Some(job) = self.job(&name).await? {
            return Ok(job);
        }
        let job = render_job(spec, settings);
        match self.post(&self.jobs(), &job).await? {
            Created::New(job) => Ok(job),
            Created::Exists => self.job(&name).await?.ok_or_else(|| unreadable("Job")),
        }
    }
}

#[async_trait]
impl JobCluster for KubeJobCluster {
    fn namespace(&self) -> &str {
        &self.namespace
    }

    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError> {
        let settings = self
            .settings
            .as_ref()
            .ok_or_else(|| ClusterError::Rejected {
                status: 403,
                reason: "ReaperOnly".to_owned(),
            })?;
        #[cfg(feature = "delivery-fixture-dispatch")]
        if self.fixture.is_some() {
            if spec.role.is_some()
                && !spec
                    .secret_ref
                    .as_deref()
                    .is_some_and(|name| name.starts_with("olympus-fixture-"))
            {
                return Err(ClusterError::Rejected {
                    status: 403,
                    reason: "FixtureSecretRequired".into(),
                });
            }
            self.handshake().await?;
        }
        let job = self.job_of(spec, settings).await?;
        let uid = job["metadata"]["uid"]
            .as_str()
            .ok_or_else(|| unreadable("Job"))?;
        let secret = render_attempt_secret(spec, settings, uid);
        // An existing Secret is that of an earlier try.
        self.post(&self.core("secrets"), &secret).await?;
        Ok(())
    }

    async fn observe(&self, job_name: &str) -> Result<Option<JobObservation>, ClusterError> {
        #[cfg(feature = "delivery-fixture-dispatch")]
        self.handshake().await?;
        let Some(job) = self.job(job_name).await? else {
            return Ok(None);
        };
        let selector = format!("batch.kubernetes.io/job-name={job_name}");
        let pods = self
            .list(&self.core("pods"), ("labelSelector", &selector))
            .await?;
        let observation = job_observation(&job, &pods).ok_or_else(|| unreadable("Job"))?;
        Ok(Some(observation))
    }

    async fn delete(&self, job_name: &str) -> Result<(), ClusterError> {
        #[cfg(feature = "delivery-fixture-dispatch")]
        self.handshake().await?;
        let path = format!("{}/{job_name}", self.jobs());
        // `Foreground` keeps the Job until its pods are gone.
        let options = json!({
            "apiVersion": "v1",
            "kind": "DeleteOptions",
            "propagationPolicy": "Foreground",
        });
        let reply = self
            .client
            .send(Method::DELETE, &path, &[], Some(&options))
            .await?;
        match reply {
            Reply::Done(_) | Reply::Refused { status: 404, .. } => Ok(()),
            Reply::Refused { status, reason, .. } => Err(ClusterError::Rejected { status, reason }),
        }
    }

    async fn job_names(&self) -> Result<Vec<String>, ClusterError> {
        #[cfg(feature = "delivery-fixture-dispatch")]
        self.handshake().await?;
        let jobs = self.list(&self.jobs(), MANAGED).await?;
        let items = jobs["items"]
            .as_array()
            .ok_or_else(|| unreadable("Job list"))?;
        items
            .iter()
            .map(|job| job["metadata"]["name"].as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| unreadable("Job list"))
    }
}
