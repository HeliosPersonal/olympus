//! Refresh configured project mirrors with repository-scoped read-only tokens.
use std::{sync::Arc, time::Duration};

use olympus_app::{
    tools::GithubApi,
    worktrees::mirror::{HostedMirror, MirrorProjects},
};
use olympus_domain::tools::Permissions;

pub struct MirrorRefresh {
    pub projects: Arc<dyn MirrorProjects>,
    pub github: Arc<dyn GithubApi>,
    pub mirror: Arc<dyn HostedMirror>,
}

impl MirrorRefresh {
    /// Refreshes every mirror once a minute until the owner of the task aborts it.
    pub async fn run(self) {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let Ok(projects) = self.projects.slugs().await else {
                tracing::warn!("cannot list mirror repositories");
                continue;
            };
            for slug in projects {
                self.refresh(&slug).await;
            }
        }
    }

    async fn refresh(&self, slug: &str) {
        let lock = match self.projects.lock(slug).await {
            Ok(Some(lock)) => lock,
            Ok(None) => return,
            Err(_) => {
                tracing::warn!("cannot lock mirror repository");
                return;
            }
        };
        let permissions = Permissions::from([("contents", "read")]);
        match self
            .github
            .installation_token(lock.repository(), &permissions)
            .await
        {
            Ok(token) => {
                if self.mirror.refresh(slug, &token).await.is_err() {
                    tracing::warn!("mirror refresh failed");
                }
            }
            Err(_) => tracing::warn!("mirror token unavailable"),
        }
        if lock.release().await.is_err() {
            tracing::warn!("cannot finish mirror refresh");
        }
    }
}
