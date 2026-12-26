//! The finding, incident task and notice of a confirmed regression.

use olympus_app::reads::ReadError;
use olympus_domain::{
    clock::Clock,
    ids::{ProjectId, RunId, StepId},
    owner_channel::{Notice, NoticeKind},
    release::observe::SampleKind,
    tasks::Brief,
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{observer, read_error};
use crate::{
    ids::new_id,
    outbox::{NewOutbox, enqueue},
    tasks::{Draft, audit_draft, insert_draft},
};

const CRITERION: &str = "Root cause identified and fixed or rollback proposed";

/// A confirmed finding of one observation.
pub(super) struct Regression {
    pub observation: Uuid,
    pub project: ProjectId,
    pub run: RunId,
    pub step: StepId,
    /// `release_target.id`.
    pub target: Uuid,
    /// `release_target.target_id`.
    pub target_name: String,
    pub generation: i64,
    pub image_digest: String,
    pub signals: Vec<SampleKind>,
}

/// Writes the finding, the incident row, at most one draft task and the notice. The caller holds
/// the task keys lock; this is the end of its transaction.
pub(super) async fn record(
    conn: &mut PgConnection,
    clock: &dyn Clock,
    regression: &Regression,
) -> Result<(), ReadError> {
    let now = clock.now();
    let project = regression.project;
    let signals: Vec<&str> = regression.signals.iter().map(|s| s.as_str()).collect();
    let finding = new_id();
    sqlx::query("INSERT INTO olympus.finding (id, project_id, run_id, step_id, kind, severity, summary, detail, created_at) VALUES ($1,$2,$3,$4,'release_regression','blocking',$5,$6,$7)")
        .bind(finding)
        .bind(project.as_uuid())
        .bind(regression.run.as_uuid())
        .bind(regression.step.as_uuid())
        .bind(format!(
            "Release regression on {} at generation {}: {}",
            regression.target_name,
            regression.generation,
            signals.join(", ")
        ))
        .bind(json!({"observation_id":regression.observation,"generation":regression.generation,
            "image_digest":regression.image_digest,"signals":signals}))
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(read_error)?;
    let suppressed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM olympus.release_incident i JOIN olympus.task t ON t.id = i.task_id WHERE i.project_id = $1 AND i.target_id = $2 AND t.lifecycle <> 'cancelled')")
        .bind(project.as_uuid())
        .bind(regression.target)
        .fetch_one(&mut *conn)
        .await
        .map_err(read_error)?;
    let actor = observer();
    let task = if suppressed {
        None
    } else {
        let title = format!(
            "Incident: {} regression at generation {}",
            regression.target_name, regression.generation
        );
        let brief = Brief {
            expected_result: format!(
                "Resolve the regression of observation {} on image {}.",
                regression.observation, regression.image_digest
            ),
            acceptance_criteria: vec![CRITERION.to_owned()],
            ..Brief::default()
        };
        let draft = Draft {
            title: &title,
            brief,
            actor: &actor,
            at: now,
        };
        Some(
            insert_draft(conn, project, draft)
                .await
                .map_err(read_error)?,
        )
    };
    sqlx::query("INSERT INTO olympus.release_incident (observation_id, project_id, target_id, finding_id, task_id, suppressed_reason, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(regression.observation)
        .bind(project.as_uuid())
        .bind(regression.target)
        .bind(finding)
        .bind(task.as_ref().map(|task| task.id.as_uuid()))
        .bind(suppressed.then_some("open_incident_exists"))
        .bind(now)
        .execute(&mut *conn)
        .await
        .map_err(read_error)?;
    let mut notice = Notice::new(NoticeKind::Incident);
    notice.project_id = Some(project);
    notice.run_id = Some(regression.run);
    notice.title = Some(format!(
        "{} generation {}: {}",
        regression.target_name,
        regression.generation,
        signals.join(", ")
    ));
    notice.task_key = task.as_ref().map(|task| task.task_key.clone());
    notice.task_title = task.as_ref().map(|task| task.title.clone());
    let row = NewOutbox {
        notice,
        priority: "high",
        dedupe_key: format!("incident:{}", regression.observation),
        decision_key: None,
    };
    enqueue(conn, clock, &row).await.map_err(read_error)?;
    if let Some(task) = task {
        audit_draft(conn, project, task.id, &actor, now)
            .await
            .map_err(read_error)?;
    }
    Ok(())
}
