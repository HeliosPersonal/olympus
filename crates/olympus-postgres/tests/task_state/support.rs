use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use olympus_app::{
    runs::StartRunOutput,
    tasks::{StartTask, TaskBoard, TaskError, TaskFilter, TaskOrder, TaskView},
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{ProjectId, RunId, TaskId},
    tasks::{Brief, TaskState},
    workflow::request_key::RequestKey,
};
use olympus_postgres::{
    PgTaskBoard,
    workflow::{
        seed::create_project_with_default_workflow,
        start_run::{StartRunCommand, start_run},
    },
};
use olympus_testkit::{ManualClock, TestDb};
use serde_json::{Value, json};

use crate::stranded::owner;

pub fn brief() -> Brief {
    Brief {
        schema_version: 1,
        expected_result: "The user can log in".into(),
        acceptance_criteria: vec!["A valid password opens the portal".into()],
        notes: String::new(),
    }
}

pub fn role_policy() -> Value {
    json!({"schema_version":1,"roles":{}})
}

fn budget() -> Value {
    json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null})
}

fn route() -> Value {
    json!({"schema_version":1,"kind":"production_only","targets":["production"]})
}

pub fn filter(state: Option<TaskState>, q: Option<&str>, order: TaskOrder) -> TaskFilter {
    TaskFilter {
        state,
        q: q.map(str::to_owned),
        limit: 100,
        order,
    }
}

pub struct Fx {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub board: PgTaskBoard,
    pub project: ProjectId,
    pub actor: Actor,
}

impl Fx {
    pub async fn new() -> Self {
        let db = TestDb::fresh().await;
        let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
            .expect("current time fits PostgreSQL precision");
        let clock = Arc::new(ManualClock::new(now));
        let actor = owner();
        let project =
            create_project_with_default_workflow(&db.app, clock.as_ref(), "tasks", "Tasks", &actor)
                .await
                .expect("seed the project");
        let board = PgTaskBoard::new(db.app.clone(), clock.clone());
        Self {
            db,
            clock,
            board,
            project,
            actor,
        }
    }

    pub async fn create(&self, title: &str) -> TaskView {
        self.clock.advance(Duration::seconds(1));
        self.board
            .create(self.project, title, &self.actor)
            .await
            .expect("create a task")
    }

    /// A draft with a complete brief, at revision 2.
    pub async fn briefed(&self, title: &str) -> TaskView {
        let task = self.create(title).await;
        self.board
            .edit(self.project, task.id, 1, title, brief(), &self.actor)
            .await
            .expect("add the brief")
    }

    pub async fn queue(
        &self,
        task: TaskId,
        priority: i16,
        before: Option<TaskId>,
    ) -> Result<TaskView, TaskError> {
        self.board
            .queue(self.project, task, priority, before, &self.actor)
            .await
    }

    pub async fn queued(&self, title: &str, priority: i16) -> TaskView {
        let task = self.briefed(title).await;
        self.queue(task.id, priority, None).await.expect("queue")
    }

    pub async fn view(&self, task: TaskId) -> TaskView {
        self.board
            .get(self.project, task)
            .await
            .expect("read the task")
            .expect("the task exists")
    }

    pub fn command(&self, task: TaskId, revision: i32, key: &str) -> StartTask {
        StartTask {
            project: self.project,
            task,
            request_key: RequestKey::try_from(key).expect("a request key"),
            expected_task_revision: revision,
            source_revision: "a".repeat(40),
            budget: serde_json::from_value(budget()).expect("budget"),
            route: serde_json::from_value(route()).expect("route"),
            role_policy: serde_json::from_value(role_policy()).expect("role policy"),
            actor: self.actor.clone(),
        }
    }

    pub async fn start(&self, task: &TaskView, key: &str) -> Result<StartRunOutput, TaskError> {
        self.board
            .start(self.command(task.id, task.revision, key))
            .await
    }

    /// Starts a run as `POST /runs` does, which leaves the task lifecycle unchanged.
    pub async fn post_run(&self, task: &TaskView, key: &str) -> RunId {
        self.clock.advance(Duration::seconds(1));
        let command = StartRunCommand {
            project_id: self.project,
            request_key: RequestKey::try_from(key).expect("a request key"),
            task_id: task.id,
            expected_task_revision: task.revision,
            workflow_key: "default".into(),
            expected_workflow_revision: None,
            source_revision: "a".repeat(40),
            role_policy: serde_json::from_value(role_policy()).expect("role policy"),
            budget: serde_json::from_value(budget()).expect("budget"),
            route: serde_json::from_value(route()).expect("route"),
            actor: self.actor.clone(),
        };
        start_run(&self.db.app, self.clock.as_ref(), command)
            .await
            .expect("start a run")
            .run
            .id
    }

    pub async fn set_run(&self, run: RunId, status: &str) {
        sqlx::query("UPDATE olympus.run SET status=$2::olympus.run_status WHERE id=$1")
            .bind(run.0)
            .bind(status)
            .execute(&self.db.admin)
            .await
            .expect("set the run status");
    }

    pub async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }

    pub async fn lifecycle(&self, task: TaskId) -> String {
        sqlx::query_scalar("SELECT lifecycle::text FROM olympus.task WHERE id=$1")
            .bind(task.0)
            .fetch_one(&self.db.admin)
            .await
            .expect("read the lifecycle")
    }
}
