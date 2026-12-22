//! Agent Jobs in a Kubernetes namespace, over the few REST calls they need.

mod client;
mod cluster;
mod observe;
mod render;
mod settings;

pub use client::{ClusterConnection, ClusterSetupError};
pub use cluster::KubeJobCluster;
pub use render::{render_attempt_secret, render_job};
pub use settings::AgentJobSettings;
