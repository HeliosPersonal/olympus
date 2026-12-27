//! What the result of an agent attempt reports, stored in one transaction.

use chrono::{DateTime, Utc};
use olympus_app::{
    delivery::ports::{DeliveryLedgerError, NewQaReview, OutOfScope, StoredFinding},
    execution::Claim,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::TaskId,
    tasks::{Brief, invalid_brief_fields, is_valid_title},
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{
    gates::was_given,
    ledger::{PgDeliveryLedger, adapter},
};
use crate::{
    ids::new_id,
    tasks::{Draft, audit_draft, insert_draft, lock_task_keys},
    tools::{claim_is_live, lock_claim},
};

const MAX_FINDINGS: usize = 50;
const MAX_LINKS: usize = 5;
const MAX_KIND_CHARS: usize = 64;
const MAX_SUMMARY_CHARS: usize = 500;
/// The limits of a task title and of the notes of its brief.
const MAX_TITLE_CHARS: usize = 200;
const MAX_NOTES_CHARS: usize = 4000;

fn cut(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

async fn insert_findings(
    conn: &mut PgConnection,
    claim: &Claim,
    findings: &[StoredFinding],
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>, DeliveryLedgerError> {
    let mut ids = Vec::new();
    for finding in findings.iter().take(MAX_FINDINGS) {
        let id = new_id();
        let severity = serde_json::to_value(finding.severity).map_err(adapter)?;
        sqlx::query(
            "INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,\
             summary,detail,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.finding_severity,$8,$9,$10)",
        )
        .bind(id)
        .bind(claim.project_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(claim.step_id.as_uuid())
        .bind(claim.attempt_id.as_uuid())
        .bind(cut(&finding.kind, MAX_KIND_CHARS))
        .bind(severity.as_str())
        .bind(cut(&finding.summary, MAX_SUMMARY_CHARS))
        .bind(json!({"responsible": finding.responsible, "agent": finding.detail}))
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(adapter)?;
        ids.push(id);
    }
    Ok(ids)
}

async fn insert_review(
    conn: &mut PgConnection,
    claim: &Claim,
    review: &NewQaReview,
    now: DateTime<Utc>,
) -> Result<(), DeliveryLedgerError> {
    // A review of a verdict that the attempt did not see is dropped; the gate then lacks one.
    if !was_given(conn, claim.attempt_id, review.verdict_id)
        .await
        .map_err(adapter)?
    {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO olympus.qa_check_review (id,project_id,run_id,verdict_id,\
         reviewer_attempt_id,approved,rationale,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) \
         ON CONFLICT (verdict_id) DO NOTHING",
    )
    .bind(new_id())
    .bind(claim.project_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(review.verdict_id)
    .bind(claim.attempt_id.as_uuid())
    .bind(review.approved)
    .bind(&review.rationale)
    .bind(now)
    .execute(conn)
    .await
    .map_err(adapter)?;
    Ok(())
}

/// The finding that reported the item.
fn source<'a>(
    findings: &'a [StoredFinding],
    ids: &'a [Uuid],
    item: &OutOfScope,
) -> impl Iterator<Item = Uuid> + 'a {
    let detail = json!([item.title, item.description]);
    findings
        .iter()
        .zip(ids)
        .filter(move |(finding, _)| {
            finding.kind == "out_of_scope"
                && json!([finding.detail["title"], finding.detail["description"]]) == detail
        })
        .map(|(_, id)| *id)
}

/// A draft task and its link for each item with a title that the run has not linked yet.
async fn link(
    conn: &mut PgConnection,
    claim: &Claim,
    actor: &Actor,
    (findings, ids): (&[StoredFinding], &[Uuid]),
    items: &[OutOfScope],
    now: DateTime<Utc>,
) -> Result<Vec<TaskId>, DeliveryLedgerError> {
    let mut tasks = Vec::new();
    for item in items {
        if tasks.len() == MAX_LINKS {
            break;
        }
        let title = cut(&item.title, MAX_TITLE_CHARS);
        let title = title.trim();
        let brief = Brief {
            notes: cut(&item.description, MAX_NOTES_CHARS),
            ..Brief::default()
        };
        let Some(finding) = source(findings, ids, item).next() else {
            continue;
        };
        if !is_valid_title(title) || !invalid_brief_fields(&brief).is_empty() {
            continue;
        }
        let linked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.finding_link \
             WHERE (run_id=$1 AND title=$2) OR finding_id=$3)",
        )
        .bind(claim.run_id.as_uuid())
        .bind(title)
        .bind(finding)
        .fetch_one(&mut *conn)
        .await
        .map_err(adapter)?;
        if linked {
            continue;
        }
        let draft = Draft {
            title,
            brief,
            actor,
            at: now,
        };
        let task = insert_draft(conn, claim.project_id, draft)
            .await
            .map_err(adapter)?;
        sqlx::query(
            "INSERT INTO olympus.finding_link (finding_id,project_id,run_id,linked_task_id,\
             title,created_at) VALUES ($1,$2,$3,$4,$5,$6)",
        )
        .bind(finding)
        .bind(claim.project_id.as_uuid())
        .bind(claim.run_id.as_uuid())
        .bind(task.id.as_uuid())
        .bind(title)
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(adapter)?;
        tasks.push(task.id);
    }
    Ok(tasks)
}

impl PgDeliveryLedger {
    pub(super) async fn store_result(
        &self,
        claim: &Claim,
        findings: Vec<StoredFinding>,
        review: Option<NewQaReview>,
        out_of_scope: Vec<OutOfScope>,
    ) -> Result<(), DeliveryLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        // The project before the run and the step, as the task board locks them.
        if !out_of_scope.is_empty() {
            lock_task_keys(&mut tx, claim.project_id)
                .await
                .map_err(adapter)?;
        }
        lock_claim(&mut tx, claim).await.map_err(adapter)?;
        let now = self.clock.now();
        if !claim_is_live(&mut tx, claim, now).await.map_err(adapter)? {
            return Err(DeliveryLedgerError::LeaseLost);
        }
        let stored: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM olympus.finding WHERE attempt_id=$1 \
             AND detail ? 'agent')",
        )
        .bind(claim.attempt_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(adapter)?;
        if stored {
            return Ok(());
        }
        let ids = insert_findings(&mut tx, claim, &findings, now).await?;
        if let Some(review) = &review {
            insert_review(&mut tx, claim, review, now).await?;
        }
        let actor = Actor::Orchestrator(claim.worker_id.clone());
        let reported = (findings.as_slice(), ids.as_slice());
        let tasks = link(&mut tx, claim, &actor, reported, &out_of_scope, now).await?;
        // Last, because the audit log takes a global lock until the commit.
        for task in tasks {
            audit_draft(&mut tx, claim.project_id, task, &actor, now)
                .await
                .map_err(adapter)?;
        }
        tx.commit().await.map_err(adapter)
    }
}
