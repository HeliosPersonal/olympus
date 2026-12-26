//! Runs one attempt as a Job: reserve an account, submit once, watch, classify.

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    agent_contract::AdapterFailure,
    agent_jobs::{AttemptOutcome, JobDenied, active_deadline_seconds, classify, token_expiry},
    agent_token::{AgentTokenKey, mint_agent_token},
    clock::SharedClock,
    domain::actor::Actor,
    ids::ArtifactId,
    storage::claims::ClaimRef,
    workflow::{failure::FailureClass, roles::Role, step_result::StepResult},
};

use crate::execution::Claim;

mod checks;

use super::ports::{
    ClusterError, DeferReason, JobCluster, JobLedger, JobLedgerError, JobRequest, JobRow, JobSpec,
    JobState, Reservation,
};

/// The deadline of a check Job.
pub(super) const CHECK_DEADLINE_SECONDS: i64 = 1800;

/// A claimed verification that wants a check Job.
pub struct CheckJobRequest<'a> {
    pub claim: &'a Claim,
    /// The bundle of the commit that is checked.
    pub input: ArtifactId,
    /// The serialized `CheckSpec`.
    pub spec: Vec<u8>,
}

/// What a held row is submitted with.
struct Submit<'a> {
    claim: &'a Claim,
    /// `None` is a check Job.
    role: Option<Role>,
    envelope: Vec<u8>,
    deadline: i64,
}

/// How long after its own deadline a Job may stay without an outcome.
const DEADLINE_PATIENCE: TimeDelta = TimeDelta::seconds(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobPace {
    /// Between two looks at the cluster.
    pub poll: Duration,
    pub submit_tries: u32,
    /// How many looks a deleted Job has to be gone.
    pub gone_polls: u32,
}

impl Default for JobPace {
    fn default() -> Self {
        Self {
            poll: Duration::from_secs(5),
            submit_tries: 10,
            gone_polls: 12,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEnd {
    Finished(AttemptOutcome),
    Denied(JobDenied),
    /// The step waits and no attempt was used.
    Deferred(DeferReason),
}

impl JobEnd {
    pub fn step_result(&self) -> StepResult {
        match self {
            Self::Finished(outcome) => outcome.step_result(),
            Self::Denied(denied) => StepResult::Failed {
                class: FailureClass::Permanent,
                message: format!("agent job denied: {}", denied.label()),
            },
            Self::Deferred(reason) => StepResult::Failed {
                class: FailureClass::Transient,
                message: format!("agent job deferred: {}", reason.as_str()),
            },
        }
    }
}

/// Dropping a running [`JobRunner::run`] leaves its Job to the next attempt or the reaper.
pub struct JobRunner {
    ledger: Arc<dyn JobLedger>,
    cluster: Arc<dyn JobCluster>,
    clock: SharedClock,
    key: AgentTokenKey,
    actor: Actor,
    pace: JobPace,
}

/// How the submission of a held Job ended.
enum Submission {
    Submitted,
    LeaseLost,
    Ended(JobEnd),
}

impl JobRunner {
    pub fn new(
        ledger: Arc<dyn JobLedger>,
        cluster: Arc<dyn JobCluster>,
        clock: SharedClock,
        key: AgentTokenKey,
        actor: Actor,
    ) -> Self {
        Self {
            ledger,
            cluster,
            clock,
            key,
            actor,
            pace: JobPace::default(),
        }
    }

    pub fn with_pace(mut self, pace: JobPace) -> Self {
        self.pace = pace;
        self
    }

    /// Runs the attempt to its end. The caller keeps the lease alive meanwhile.
    pub async fn run(&self, request: &JobRequest<'_>) -> Result<JobEnd, JobLedgerError> {
        let row = loop {
            let namespace = self.cluster.namespace();
            match self.ledger.reserve(&self.actor, request, namespace).await? {
                Reservation::Held(row) => break row,
                Reservation::Previous(row) => {
                    if !self.remove(&row.job_name).await {
                        // The row stays open for the next attempt or the reaper.
                        return Ok(JobEnd::Finished(AttemptOutcome::ClusterUnavailable));
                    }
                    self.finish(&row, &AttemptOutcome::Deleted).await?;
                }
                Reservation::NoCapacity => {
                    let reason = DeferReason::AccountAtCapacity;
                    return self.defer(request.claim, reason).await;
                }
                Reservation::QuotaParked(until) => {
                    let parked = AttemptOutcome::Adapter(AdapterFailure::QuotaExhausted {
                        reset_at: Some(until),
                    });
                    return Ok(JobEnd::Finished(parked));
                }
                Reservation::AccountExpired => {
                    let expired = AttemptOutcome::Adapter(AdapterFailure::AuthExpired);
                    return Ok(JobEnd::Finished(expired));
                }
                Reservation::Denied(denied) => {
                    let attempt = request.claim.attempt_id;
                    tracing::warn!(%attempt, reason = denied.label(), "agent Job denied");
                    return Ok(JobEnd::Denied(denied));
                }
                Reservation::LeaseLost => {
                    return Ok(JobEnd::Finished(AttemptOutcome::LeaseLost));
                }
            }
        };
        let deadline = active_deadline_seconds(request.envelope.budget.max_wall_ms);
        let Ok(envelope) = serde_json::to_vec(request.envelope) else {
            // `reserve` has serialized the same envelope.
            let outcome = AttemptOutcome::Rejected;
            self.remove_and_finish(&row, &outcome).await?;
            return Ok(JobEnd::Finished(outcome));
        };
        let submit = Submit {
            claim: request.claim,
            role: Some(request.envelope.role),
            envelope,
            deadline,
        };
        self.submit_and_watch(submit, &row).await
    }

    async fn submit_and_watch(
        &self,
        submit: Submit<'_>,
        row: &JobRow,
    ) -> Result<JobEnd, JobLedgerError> {
        let claim = ClaimRef {
            step_id: submit.claim.step_id,
            fencing_token: submit.claim.fencing_token,
        };
        let deadline = submit.deadline;
        match self.submit(submit, row, &claim).await? {
            Submission::Submitted => {
                let latest = row.created_at + TimeDelta::seconds(deadline) + DEADLINE_PATIENCE;
                self.watch(row, &claim, latest).await
            }
            Submission::LeaseLost => self.lose(row).await,
            Submission::Ended(end) => Ok(end),
        }
    }

    async fn submit(
        &self,
        submit: Submit<'_>,
        row: &JobRow,
        claim: &ClaimRef,
    ) -> Result<Submission, JobLedgerError> {
        let Submit {
            claim: step,
            role,
            envelope,
            deadline,
        } = submit;
        let expires = token_expiry(self.clock.now(), deadline);
        let spec = JobSpec {
            attempt_id: row.attempt_id,
            project_id: row.project_id,
            run_id: row.run_id,
            role,
            image: row.image.clone(),
            operation_key: row.operation_key.clone(),
            secret_ref: row.secret_ref.clone(),
            egress_revision: row.egress_revision,
            active_deadline_seconds: deadline,
            envelope,
            token: mint_agent_token(
                self.key.as_bytes(),
                row.attempt_id,
                claim.fencing_token,
                expires,
            ),
        };
        // Before the first create, so that a row still `reserved` was never sent.
        if row.state == JobState::Reserved
            && !self
                .ledger
                .set_state(row.attempt_id, JobState::Uncertain)
                .await?
        {
            // Another party closed the row, so no Job may be created for it.
            return Ok(Submission::LeaseLost);
        }
        for attempt in 0..self.pace.submit_tries {
            if attempt > 0 {
                tokio::time::sleep(self.pace.poll).await;
                if !self.ledger.holds(claim).await? {
                    return Ok(Submission::LeaseLost);
                }
            }
            let Err(error) = self.cluster.create(&spec).await else {
                self.ledger
                    .set_state(row.attempt_id, JobState::Submitted)
                    .await?;
                tracing::info!(job = %row.job_name, "agent Job submitted");
                return Ok(Submission::Submitted);
            };
            tracing::warn!(job = %row.job_name, %error, "agent Job not submitted");
            match error {
                // The row says `uncertain` already.
                ClusterError::Unavailable(_) => {}
                // A check Job does not wait for room: its verification is tried again.
                ClusterError::Quota if role.is_none() => break,
                ClusterError::Quota => {
                    self.remove_and_finish(row, &AttemptOutcome::Deleted)
                        .await?;
                    let end = self.defer(step, DeferReason::ClusterQuota).await?;
                    return Ok(Submission::Ended(end));
                }
                ClusterError::Rejected { .. } => return self.reject(row).await,
            }
        }
        let outcome = AttemptOutcome::ClusterUnavailable;
        self.remove_and_finish(row, &outcome).await?;
        Ok(Submission::Ended(JobEnd::Finished(outcome)))
    }

    async fn watch(
        &self,
        row: &JobRow,
        claim: &ClaimRef,
        latest: DateTime<Utc>,
    ) -> Result<JobEnd, JobLedgerError> {
        loop {
            if !self.ledger.holds(claim).await? {
                return self.lose(row).await;
            }
            let now = self.clock.now();
            let outcome = if now > latest {
                Some(AttemptOutcome::DeadlineExceeded)
            } else {
                match self.cluster.observe(&row.job_name).await {
                    Ok(observed) => classify(observed.as_ref(), now),
                    Err(error) => {
                        tracing::warn!(job = %row.job_name, %error, "agent Job not observed");
                        None
                    }
                }
            };
            if let Some(outcome) = outcome {
                // Such a Job may still run or start later.
                let unsettled = matches!(
                    outcome,
                    AttemptOutcome::ImagePullFailed
                        | AttemptOutcome::PodMissing
                        | AttemptOutcome::DeadlineExceeded
                );
                if unsettled {
                    self.remove_and_finish(row, &outcome).await?;
                } else {
                    self.finish(row, &outcome).await?;
                }
                return Ok(JobEnd::Finished(outcome));
            }
            tokio::time::sleep(self.pace.poll).await;
        }
    }

    async fn reject(&self, row: &JobRow) -> Result<Submission, JobLedgerError> {
        let outcome = AttemptOutcome::Rejected;
        self.remove_and_finish(row, &outcome).await?;
        Ok(Submission::Ended(JobEnd::Finished(outcome)))
    }

    async fn lose(&self, row: &JobRow) -> Result<JobEnd, JobLedgerError> {
        let outcome = AttemptOutcome::LeaseLost;
        self.remove_and_finish(row, &outcome).await?;
        Ok(JobEnd::Finished(outcome))
    }

    async fn defer(&self, claim: &Claim, reason: DeferReason) -> Result<JobEnd, JobLedgerError> {
        let deferred = self.ledger.defer(&self.actor, claim, reason).await?;
        let attempt = claim.attempt_id;
        tracing::info!(%attempt, reason = reason.as_str(), deferred, "agent Job deferred");
        Ok(JobEnd::Deferred(reason))
    }

    /// Closes the row only when the Job is gone. An open row keeps the account until the next
    /// attempt or the reaper has removed the Job.
    async fn remove_and_finish(
        &self,
        row: &JobRow,
        outcome: &AttemptOutcome,
    ) -> Result<(), JobLedgerError> {
        if self.remove(&row.job_name).await {
            self.finish(row, outcome).await?;
        }
        Ok(())
    }

    async fn finish(&self, row: &JobRow, outcome: &AttemptOutcome) -> Result<(), JobLedgerError> {
        self.ledger
            .finish(&self.actor, row.attempt_id, outcome)
            .await?;
        tracing::info!(job = %row.job_name, outcome = outcome.label(), "agent Job finished");
        Ok(())
    }

    /// Deletes a Job and waits for it to go. Returns whether it is gone.
    async fn remove(&self, job_name: &str) -> bool {
        if let Err(error) = self.cluster.delete(job_name).await {
            tracing::warn!(job = job_name, %error, "agent Job not deleted");
            return false;
        }
        for look in 0..self.pace.gone_polls {
            if look > 0 {
                tokio::time::sleep(self.pace.poll).await;
            }
            match self.cluster.observe(job_name).await {
                Ok(None) => return true,
                Ok(Some(_)) => {}
                Err(error) => {
                    tracing::warn!(job = job_name, %error, "deleted agent Job not observed");
                }
            }
        }
        tracing::warn!(job = job_name, "deleted agent Job is still there");
        false
    }
}
