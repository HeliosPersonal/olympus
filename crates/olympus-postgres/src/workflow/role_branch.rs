//! PostgreSQL record of the branch and the heads that each role of a run owns.

use async_trait::async_trait;
use olympus_app::worktrees::ports::{
    BranchLedgerError, NewRoleBranch, RoleBranchRow, RoleBranches, RunWorkspaceFacts,
};
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::{ProjectId, RunId},
    workflow::roles::Role,
};
use serde_json::json;
use sqlx::{PgPool, Row, postgres::PgRow};

use crate::{
    ids::new_id,
    storage::audit::{self, NewAudit},
};

const BRANCH_CONSTRAINT: &str = "role_branch_project_id_branch_key";

/// The last recorded head of the branch `b`, else its base.
const CURRENT_HEAD: &str = "COALESCE((SELECT h.head_sha FROM olympus.role_branch_head h \
    WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1),b.base_sha)";

/// The columns of a [`RoleBranchRow`] before `head_sha`.
const COLUMNS: &str = "b.id,b.project_id,b.run_id,b.role,b.branch,b.base_sha";

pub struct PgRoleBranches {
    pool: PgPool,
    clock: SharedClock,
}

impl PgRoleBranches {
    pub fn new(pool: PgPool, clock: SharedClock) -> Self {
        Self { pool, clock }
    }
}

fn adapter(error: impl std::error::Error + Send + Sync + 'static) -> BranchLedgerError {
    BranchLedgerError::Adapter(Box::new(error))
}

fn decode(row: &PgRow) -> Result<RoleBranchRow, BranchLedgerError> {
    Ok(RoleBranchRow {
        id: row.try_get("id").map_err(adapter)?,
        project_id: ProjectId::from_uuid(row.try_get("project_id").map_err(adapter)?),
        run_id: RunId::from_uuid(row.try_get("run_id").map_err(adapter)?),
        role: row
            .try_get::<String, _>("role")
            .map_err(adapter)?
            .parse()
            .map_err(adapter)?,
        branch: row.try_get("branch").map_err(adapter)?,
        base_sha: row.try_get("base_sha").map_err(adapter)?,
        head_sha: row.try_get("head_sha").map_err(adapter)?,
    })
}

#[async_trait]
impl RoleBranches for PgRoleBranches {
    async fn project_slug(&self, project: ProjectId) -> Result<Option<String>, BranchLedgerError> {
        sqlx::query_scalar("SELECT slug FROM olympus.project WHERE id=$1")
            .bind(project.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)
    }

    async fn project_repository(
        &self,
        project: ProjectId,
    ) -> Result<Option<String>, BranchLedgerError> {
        sqlx::query_scalar("SELECT repository FROM olympus.project_repository WHERE project_id=$1")
            .bind(project.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(adapter)
    }

    async fn branch_run(
        &self,
        project: ProjectId,
        branch: &str,
    ) -> Result<Option<RunId>, BranchLedgerError> {
        let run = sqlx::query_scalar(
            "SELECT run_id FROM olympus.role_branch WHERE project_id=$1 AND branch=$2",
        )
        .bind(project.as_uuid())
        .bind(branch)
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?;
        Ok(run.map(RunId::from_uuid))
    }

    async fn run_facts(
        &self,
        project: ProjectId,
        run: RunId,
    ) -> Result<Option<RunWorkspaceFacts>, BranchLedgerError> {
        let facts: Option<(String, String, String)> = sqlx::query_as(
            "SELECT p.slug,t.task_key,r.source_revision FROM olympus.run r \
             JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id \
             JOIN olympus.project p ON p.id=r.project_id \
             WHERE r.project_id=$1 AND r.id=$2",
        )
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?;
        Ok(facts.map(
            |(project_slug, task_key, source_revision)| RunWorkspaceFacts {
                project_slug,
                task_key,
                source_revision,
            },
        ))
    }

    async fn find(
        &self,
        project: ProjectId,
        run: RunId,
        role: Role,
    ) -> Result<Option<RoleBranchRow>, BranchLedgerError> {
        sqlx::query(&format!(
            "SELECT {COLUMNS},{CURRENT_HEAD} AS head_sha FROM olympus.role_branch b \
             WHERE b.project_id=$1 AND b.run_id=$2 AND b.role=$3"
        ))
        .bind(project.as_uuid())
        .bind(run.as_uuid())
        .bind(role.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(adapter)?
        .as_ref()
        .map(decode)
        .transpose()
    }

    async fn for_run(&self, run: RunId) -> Result<Vec<(String, RoleBranchRow)>, BranchLedgerError> {
        sqlx::query(&format!(
            "SELECT p.slug,{COLUMNS},{CURRENT_HEAD} AS head_sha FROM olympus.role_branch b \
             JOIN olympus.project p ON p.id=b.project_id WHERE b.run_id=$1 ORDER BY b.role"
        ))
        .bind(run.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(adapter)?
        .iter()
        .map(|row| Ok((row.try_get("slug").map_err(adapter)?, decode(row)?)))
        .collect()
    }

    async fn insert(
        &self,
        actor: &Actor,
        new: NewRoleBranch,
    ) -> Result<RoleBranchRow, BranchLedgerError> {
        let id = new_id();
        let now = self.clock.now();
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        let inserted = sqlx::query(
            "INSERT INTO olympus.role_branch \
             (id,project_id,run_id,role,branch,base_sha,created_by,created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (run_id,role) DO NOTHING",
        )
        .bind(id)
        .bind(new.project_id.as_uuid())
        .bind(new.run_id.as_uuid())
        .bind(new.role.as_str())
        .bind(&new.branch)
        .bind(&new.base_sha)
        .bind(actor.as_history_string())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            let taken = error
                .as_database_error()
                .is_some_and(|db| db.constraint() == Some(BRANCH_CONSTRAINT));
            if taken {
                BranchLedgerError::BranchTaken
            } else {
                adapter(error)
            }
        })?
        .rows_affected();
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS},{CURRENT_HEAD} AS head_sha FROM olympus.role_branch b WHERE b.run_id=$1 AND b.role=$2"
        ))
        .bind(new.run_id.as_uuid())
        .bind(new.role.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(adapter)?;
        let stored = decode(&row)?;
        if inserted == 1 {
            // Last statement: the append takes a global lock until commit.
            let event = NewAudit {
                project_id: Some(new.project_id),
                actor: actor.clone(),
                event_name: "worktree.role_branch.created",
                payload: json!({
                    "schema_version": 1,
                    "run_id": new.run_id,
                    "role": new.role,
                    "branch": new.branch,
                    "base_sha": new.base_sha,
                }),
                occurred_at: now,
            };
            audit::append(&mut tx, &event).await.map_err(adapter)?;
        }
        tx.commit().await.map_err(adapter)?;
        Ok(stored)
    }

    async fn record_conflict(
        &self,
        actor: &Actor,
        project: ProjectId,
        run: RunId,
        role: Role,
        pinned: &str,
        requested: &str,
    ) -> Result<(), BranchLedgerError> {
        let event = NewAudit {
            project_id: Some(project),
            actor: actor.clone(),
            event_name: "worktree.role_branch.conflict",
            payload: json!({
                "schema_version": 1,
                "run_id": run,
                "role": role,
                "pinned": pinned,
                "requested": requested,
            }),
            occurred_at: self.clock.now(),
        };
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        audit::append(&mut tx, &event).await.map_err(adapter)?;
        tx.commit().await.map_err(adapter)
    }

    async fn record_head(
        &self,
        actor: &Actor,
        branch: &RoleBranchRow,
        head_sha: &str,
        files_changed: i32,
    ) -> Result<bool, BranchLedgerError> {
        let mut tx = self.pool.begin().await.map_err(adapter)?;
        // The application role may not lock rows, so the writers of a branch take this lock.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("role_branch:{}", branch.id))
            .execute(&mut *tx)
            .await
            .map_err(adapter)?;
        let current: String = sqlx::query_scalar(&format!(
            "SELECT {CURRENT_HEAD} FROM olympus.role_branch b WHERE b.id=$1"
        ))
        .bind(branch.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(adapter)?;
        if current == head_sha {
            return Ok(false);
        }
        if current != branch.head_sha {
            return Err(BranchLedgerError::HeadMoved);
        }
        let inserted = sqlx::query(
            "INSERT INTO olympus.role_branch_head \
             (id,project_id,role_branch_id,head_sha,files_changed,recorded_by,recorded_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (role_branch_id,head_sha) DO NOTHING",
        )
        .bind(new_id())
        .bind(branch.project_id.as_uuid())
        .bind(branch.id)
        .bind(head_sha)
        .bind(files_changed)
        .bind(actor.as_history_string())
        .bind(self.clock.now())
        .execute(&mut *tx)
        .await
        .map_err(adapter)?
        .rows_affected();
        tx.commit().await.map_err(adapter)?;
        Ok(inserted == 1)
    }
}
