//! Runs one verification as a check Job: the flow of [`JobRunner::run`] without an account.

use olympus_domain::agent_jobs::AttemptOutcome;

use super::{CHECK_DEADLINE_SECONDS, CheckJobRequest, JobEnd, JobRunner, Submit};
use crate::agent_jobs::ports::{JobLedgerError, Reservation};

impl JobRunner {
    /// Runs the check Job to its end and returns it with the image of its row.
    pub async fn run_checks(
        &self,
        request: &CheckJobRequest<'_>,
    ) -> Result<(JobEnd, Option<String>), JobLedgerError> {
        let unavailable = JobEnd::Finished(AttemptOutcome::ClusterUnavailable);
        let row = loop {
            let namespace = self.cluster.namespace();
            let reserved =
                self.ledger
                    .reserve_checks(&self.actor, request.claim, namespace, request.input);
            match reserved.await? {
                Reservation::Held(row) => break row,
                Reservation::Previous(row) => {
                    if !self.remove(&row.job_name).await {
                        return Ok((unavailable, None));
                    }
                    self.finish(&row, &AttemptOutcome::Deleted).await?;
                }
                Reservation::Denied(denied) => {
                    let attempt = request.claim.attempt_id;
                    tracing::warn!(%attempt, reason = denied.label(), "check Job denied");
                    return Ok((JobEnd::Denied(denied), None));
                }
                Reservation::LeaseLost => {
                    return Ok((JobEnd::Finished(AttemptOutcome::LeaseLost), None));
                }
                // A check Job takes no account.
                Reservation::NoCapacity
                | Reservation::QuotaParked(_)
                | Reservation::AccountExpired => return Ok((unavailable, None)),
            }
        };
        let submit = Submit {
            claim: request.claim,
            role: None,
            envelope: request.spec.clone(),
            deadline: CHECK_DEADLINE_SECONDS,
        };
        let end = self.submit_and_watch(submit, &row).await?;
        Ok((end, row.image))
    }
}
