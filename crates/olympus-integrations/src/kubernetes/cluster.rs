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
    settings: AgentJobSettings,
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
            settings,
        })
    }

    fn jobs(&self) -> String {
        format!("/apis/batch/v1/namespaces/{}/jobs", self.settings.namespace)
    }

    /// A resource of the core API.
    fn core(&self, resource: &str) -> String {
        format!("/api/v1/namespaces/{}/{resource}", self.settings.namespace)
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
    async fn job_of(&self, spec: &JobSpec) -> Result<Value, ClusterError> {
        let name = job_name(spec.attempt_id);
        if let Some(job) = self.job(&name).await? {
            return Ok(job);
        }
        let job = render_job(spec, &self.settings);
        match self.post(&self.jobs(), &job).await? {
            Created::New(job) => Ok(job),
            Created::Exists => self.job(&name).await?.ok_or_else(|| unreadable("Job")),
        }
    }
}

#[async_trait]
impl JobCluster for KubeJobCluster {
    fn namespace(&self) -> &str {
        &self.settings.namespace
    }

    async fn create(&self, spec: &JobSpec) -> Result<(), ClusterError> {
        let job = self.job_of(spec).await?;
        let uid = job["metadata"]["uid"]
            .as_str()
            .ok_or_else(|| unreadable("Job"))?;
        let secret = render_attempt_secret(spec, &self.settings, uid);
        // An existing Secret is that of an earlier try.
        self.post(&self.core("secrets"), &secret).await?;
        Ok(())
    }

    async fn observe(&self, job_name: &str) -> Result<Option<JobObservation>, ClusterError> {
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
