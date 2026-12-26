//! The owner's compatibility statement, what a regressed release has as a rollback, and the
//! binding facts of a prepared rollback run.

use olympus_app::{
    reads::ReadError,
    release::approval::{RollbackStatement, RollbackView, StatementError, StatementOutcome},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    release::{
        approval::approval_page_path,
        is_commit_sha, is_image_digest,
        rollback::{RollbackFacts, evaluate},
    },
};
use sqlx::{PgConnection, Row, postgres::PgRow};
use uuid::Uuid;

use super::approval::{PgReleaseApproval, read_error};
use crate::ids::new_id;

const EVIDENCE_CHARS: usize = 500;

/// Whether the target has a later observation than `o`, which makes its finding stale.
macro_rules! later_observation {
    () => {
        "EXISTS(SELECT 1 FROM olympus.release_observation n WHERE n.project_id = o.project_id AND n.target_id = o.target_id AND (n.started_at, n.id) > (o.started_at, o.id))"
    };
}

/// Every observation with the digest before it, the statement about that pair and the proposal.
const FACTS: &str = concat!(
    "SELECT o.id, o.project_id, o.run_id, o.target_id, t.target_id AS target_name, o.status, o.generation, \
    t.base_digest IS NOT DISTINCT FROM o.image_digest AND NOT ",
    later_observation!(),
    " AS live, ra.target_revision AS previous, \
    s.id AS statement_id, s.to_source_sha, s.migrations_added, s.infisical_compatible, rr.run_id AS rollback_run, \
    EXISTS(SELECT 1 FROM olympus.release_observation h WHERE h.project_id = o.project_id AND h.target_id = o.target_id AND h.image_digest = ra.target_revision AND h.status = 'healthy') AS seen_healthy \
    FROM olympus.release_observation o \
    JOIN olympus.release_target t ON t.id = o.target_id \
    JOIN olympus.operation op ON op.id = o.operation_id \
    LEFT JOIN olympus.release_approval ra ON ra.project_id = op.project_id AND ra.operation_key = op.operation_key \
    LEFT JOIN olympus.release_rollback_statement s ON s.project_id = o.project_id AND s.target_id = o.target_id AND s.from_digest = o.image_digest AND s.to_digest = ra.target_revision \
    LEFT JOIN olympus.release_rollback rr ON rr.observation_id = o.id",
);

fn get<'r, T>(row: &'r PgRow, column: &str) -> Result<T, sqlx::Error>
where
    T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column)
}

/// The facts of one observation.
pub(super) struct Observed {
    pub observation: Uuid,
    pub project: ProjectId,
    /// `release_target.id`.
    pub target: Uuid,
    /// `release_target.target_id`.
    pub target_name: String,
    pub status: String,
    pub generation: i64,
    /// The observed digest is still the live one and no later rollout was observed.
    pub live: bool,
    /// The statement's id and commit.
    pub statement: Option<(Uuid, String)>,
    pub rollback_run: Option<RunId>,
    pub facts: RollbackFacts,
}

impl Observed {
    fn read(row: &PgRow) -> Result<Self, sqlx::Error> {
        let status: String = get(row, "status")?;
        let previous: Option<String> = get(row, "previous")?;
        let statement_id: Option<Uuid> = get(row, "statement_id")?;
        let sha: Option<String> = get(row, "to_source_sha")?;
        let migrations: Option<i32> = get(row, "migrations_added")?;
        let compatible: Option<bool> = get(row, "infisical_compatible")?;
        Ok(Self {
            observation: get(row, "id")?,
            project: ProjectId::from_uuid(get(row, "project_id")?),
            target: get(row, "target_id")?,
            target_name: get(row, "target_name")?,
            generation: get(row, "generation")?,
            live: get(row, "live")?,
            statement: statement_id.zip(sha),
            rollback_run: get::<Option<Uuid>>(row, "rollback_run")?.map(RunId),
            facts: RollbackFacts {
                cause_known: status == "finding",
                previous_digest: previous.is_some(),
                previous_seen_healthy: get(row, "seen_healthy")?,
                statement: migrations.zip(compatible),
            },
            status,
        })
    }
}

/// The findings on a still-live digest that have no proposal, oldest first.
pub(super) async fn unproposed(conn: &mut PgConnection) -> Result<Vec<Observed>, sqlx::Error> {
    let sql = format!(
        "{FACTS} WHERE o.status = 'finding' AND rr.run_id IS NULL AND t.base_digest = o.image_digest ORDER BY o.closed_at, o.id"
    );
    let rows = sqlx::query(&sql).fetch_all(conn).await?;
    rows.iter().map(Observed::read).collect()
}

pub(super) async fn observed(
    conn: &mut PgConnection,
    observation: Uuid,
) -> Result<Observed, sqlx::Error> {
    let sql = format!("{FACTS} WHERE o.id = $1");
    let row = sqlx::query(&sql).bind(observation).fetch_one(conn).await?;
    Observed::read(&row)
}

/// What a prepared rollback run may be approved for.
pub(crate) struct Proposal {
    /// `release_target.target_id`.
    pub target: String,
    pub from_digest: String,
    pub to_digest: String,
    pub to_source_sha: String,
    pub statement: Uuid,
    pub migrations_added: i32,
    pub infisical_compatible: bool,
    /// The target was released again, or its live digest is not the one to roll back from.
    pub replaced: bool,
}

pub(super) async fn proposal(
    conn: &mut PgConnection,
    project: ProjectId,
    run: RunId,
) -> Result<Option<Proposal>, sqlx::Error> {
    let sql = concat!(
        "SELECT t.target_id, s.id, s.from_digest, s.to_digest, s.to_source_sha, s.migrations_added, s.infisical_compatible, t.base_digest IS DISTINCT FROM s.from_digest OR ",
        later_observation!(),
        " AS replaced FROM olympus.release_rollback rr JOIN olympus.release_observation o ON o.id = rr.observation_id \
        JOIN olympus.release_rollback_statement s ON s.id = rr.statement_id \
        JOIN olympus.release_target t ON t.id = rr.target_id WHERE rr.project_id = $1 AND rr.run_id = $2"
    );
    let row = sqlx::query(sql)
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .fetch_optional(conn)
        .await?;
    row.map(|row| {
        Ok(Proposal {
            target: get(&row, "target_id")?,
            statement: get(&row, "id")?,
            from_digest: get(&row, "from_digest")?,
            to_digest: get(&row, "to_digest")?,
            to_source_sha: get(&row, "to_source_sha")?,
            migrations_added: get(&row, "migrations_added")?,
            infisical_compatible: get(&row, "infisical_compatible")?,
            replaced: get(&row, "replaced")?,
        })
    })
    .transpose()
}

fn is_valid(statement: &RollbackStatement) -> bool {
    is_image_digest(&statement.from_digest)
        && is_image_digest(&statement.to_digest)
        && statement.from_digest != statement.to_digest
        && is_commit_sha(&statement.to_source_sha)
        && statement.migrations_added >= 0
        && (1..=EVIDENCE_CHARS).contains(&statement.evidence.chars().count())
        && !statement.evidence.contains('\0')
}

impl PgReleaseApproval {
    pub(super) async fn store_statement(
        &self,
        actor: &Actor,
        project: ProjectId,
        target: &str,
        statement: RollbackStatement,
    ) -> Result<StatementOutcome, StatementError> {
        if !is_valid(&statement) {
            return Err(StatementError::Invalid);
        }
        let mut tx = self.pool.begin().await.map_err(read_error)?;
        let target: Uuid = sqlx::query_scalar(
            "SELECT id FROM olympus.release_target WHERE project_id = $1 AND target_id = $2",
        )
        .bind(project.as_uuid())
        .bind(target)
        .fetch_optional(&mut *tx)
        .await
        .map_err(read_error)?
        .ok_or(StatementError::TargetNotFound)?;
        let contradicts: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM olympus.release_candidate WHERE project_id = $1 AND image_digest = $2 AND source_sha <> $3)")
            .bind(project.as_uuid())
            .bind(&statement.to_digest)
            .bind(&statement.to_source_sha)
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
        if contradicts {
            return Err(StatementError::Conflict);
        }
        let id = new_id();
        let inserted = sqlx::query("INSERT INTO olympus.release_rollback_statement (id, project_id, target_id, from_digest, to_digest, to_source_sha, migrations_added, infisical_compatible, evidence, recorded_by, recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT (project_id, target_id, from_digest, to_digest) DO NOTHING")
            .bind(id)
            .bind(project.as_uuid())
            .bind(target)
            .bind(&statement.from_digest)
            .bind(&statement.to_digest)
            .bind(&statement.to_source_sha)
            .bind(statement.migrations_added)
            .bind(statement.infisical_compatible)
            .bind(&statement.evidence)
            .bind(actor.as_history_string())
            .bind(self.clock.now())
            .execute(&mut *tx)
            .await
            .map_err(read_error)?;
        if inserted.rows_affected() == 1 {
            tx.commit().await.map_err(read_error)?;
            return Ok(StatementOutcome::Recorded { id });
        }
        let same: bool = sqlx::query_scalar("SELECT to_source_sha = $5 AND migrations_added = $6 AND infisical_compatible = $7 AND evidence = $8 FROM olympus.release_rollback_statement WHERE project_id = $1 AND target_id = $2 AND from_digest = $3 AND to_digest = $4")
            .bind(project.as_uuid())
            .bind(target)
            .bind(&statement.from_digest)
            .bind(&statement.to_digest)
            .bind(&statement.to_source_sha)
            .bind(statement.migrations_added)
            .bind(statement.infisical_compatible)
            .bind(&statement.evidence)
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
        if same {
            Ok(StatementOutcome::Duplicate)
        } else {
            Err(StatementError::Conflict)
        }
    }

    pub(super) async fn read_rollback(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<Option<RollbackView>>, ReadError> {
        let mut conn = self.pool.acquire().await.map_err(read_error)?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM olympus.run WHERE id = $1 AND project_id = $2)",
        )
        .bind(run.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&mut *conn)
        .await
        .map_err(read_error)?;
        if !exists {
            return Ok(None);
        }
        let sql = format!(
            "{FACTS} WHERE o.project_id = $1 AND o.run_id = $2 ORDER BY o.started_at DESC, o.id DESC LIMIT 1"
        );
        let row = sqlx::query(&sql)
            .bind(project.as_uuid())
            .bind(run.as_uuid())
            .fetch_optional(&mut *conn)
            .await
            .map_err(read_error)?;
        let Some(row) = row else {
            return Ok(Some(None));
        };
        let observed = Observed::read(&row).map_err(read_error)?;
        let view = |state: &str, reason: Option<&str>, rollback: Option<RunId>| RollbackView {
            observation_id: observed.observation,
            state: state.to_owned(),
            blocked_reason: reason.map(str::to_owned),
            rollback_run_id: rollback,
            approval_page: rollback.map(|run| approval_page_path(project, run, "approval")),
        };
        if let Some(rollback) = observed.rollback_run {
            return Ok(Some(Some(view("proposed", None, Some(rollback)))));
        }
        let decided =
            observed.status == "unknown" || (observed.status == "finding" && observed.live);
        Ok(Some(
            evaluate(&observed.facts)
                .err()
                .filter(|_| decided)
                .map(|reason| view("blocked", Some(reason.code()), None)),
        ))
    }
}
