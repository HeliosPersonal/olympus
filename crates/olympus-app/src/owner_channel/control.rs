//! Pausing and resuming all work, and cancelling one run.

use std::sync::Arc;

use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    owner_channel::{PauseAllOutcome, ResumeAllOutcome},
};

use super::{ControlError, OwnerStore, RunControl};
use crate::{
    capacity::CapacityControl,
    tasks::{RunCancel, TaskBoard},
};

const CANCEL_REASON: &str = "Cancelled from Telegram";

pub struct OwnerControl {
    pub capacity: Arc<dyn CapacityControl>,
    pub store: Arc<dyn OwnerStore>,
    pub runs: Arc<dyn RunControl>,
    pub tasks: Arc<dyn TaskBoard>,
}

impl OwnerControl {
    /// Sets the shared Job cap to zero and remembers the previous one.
    pub async fn pause_all(&self, actor: &Actor) -> Result<PauseAllOutcome, ControlError> {
        let active = self.store.active_pause().await?.is_some();
        let cap = self.cap().await?;
        // An active pause with an open cap is set again, so that the pause holds.
        if cap == 0 {
            return Ok(if active {
                PauseAllOutcome::AlreadyPaused
            } else {
                PauseAllOutcome::CapAlreadyZero
            });
        }
        self.store.save_pause(actor, cap).await?;
        if let Err(error) = self.capacity.set_max_active(actor, 0).await {
            self.store.end_pause().await?;
            return Err(ControlError::Capacity(error));
        }
        Ok(PauseAllOutcome::Paused { previous: cap })
    }

    pub async fn resume_all(&self, actor: &Actor) -> Result<ResumeAllOutcome, ControlError> {
        let Some(pause) = self.store.active_pause().await? else {
            return Ok(ResumeAllOutcome::NotPausedByBot {
                cap: self.cap().await?,
            });
        };
        let restored = pause.previous_max_active;
        self.capacity
            .set_max_active(actor, restored)
            .await
            .map_err(ControlError::Capacity)?;
        self.store.end_pause().await?;
        Ok(ResumeAllOutcome::Resumed { restored })
    }

    pub async fn cancel(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
    ) -> Result<RunCancel, ControlError> {
        self.tasks
            .cancel_run(project, run, CANCEL_REASON, actor)
            .await
            .map_err(ControlError::Task)
    }

    async fn cap(&self) -> Result<i32, ControlError> {
        let cap = self.capacity.agent_cap().await;
        Ok(cap.map_err(ControlError::Capacity)?.max_active)
    }
}
