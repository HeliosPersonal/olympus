//! AC-16 analyst worker for free-text task intake on a disposable PostgreSQL
//! (portfolio-expansion T19).

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

use std::collections::VecDeque;
use std::future::pending;
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use olympus_app::tasks::{OwnerScope, TaskAnalyst, TaskBoard, TaskIntakeStore, TaskScope};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId, TaskId},
    tasks::{
        AnalystInput, AnalystOutput, AuthorKind, BriefPatch, FailureCode, IntakeStatus, TaskState,
        ThreadState,
    },
};
use olympus_orchestrator::task_intake::{RunOnce, TaskIntakeWorker, parse_analyst_output};
use olympus_postgres::{
    PgTaskBoard, PgTaskIntakeStore, workflow::seed::create_project_with_default_workflow,
};
use olympus_testkit::{ManualClock, TestDb, new_id};

/// Returns its scripted replies in order and records every input it receives.
#[derive(Default)]
struct ScriptedAnalyst {
    replies: Mutex<VecDeque<Result<AnalystOutput, FailureCode>>>,
    seen: Mutex<Vec<AnalystInput>>,
}

impl ScriptedAnalyst {
    fn with(replies: Vec<Result<AnalystOutput, FailureCode>>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            seen: Mutex::default(),
        })
    }

    fn seen(&self) -> Vec<AnalystInput> {
        self.seen.lock().expect("lock the inputs").clone()
    }
}

#[async_trait]
impl TaskAnalyst for ScriptedAnalyst {
    async fn analyze(&self, input: AnalystInput) -> Result<AnalystOutput, FailureCode> {
        self.seen.lock().expect("lock the inputs").push(input);
        self.replies
            .lock()
            .expect("lock the replies")
            .pop_front()
            .expect("a scripted reply for each analysis")
    }
}

/// Never answers, so only the worker deadline can end the attempt.
struct SilentAnalyst;

#[async_trait]
impl TaskAnalyst for SilentAnalyst {
    async fn analyze(&self, _input: AnalystInput) -> Result<AnalystOutput, FailureCode> {
        pending().await
    }
}

/// One project with an owner, an intake store and a task board on a clean database.
struct Fx {
    _db: TestDb,
    clock: Arc<ManualClock>,
    board: PgTaskBoard,
    store: Arc<dyn TaskIntakeStore>,
    project: ProjectId,
    member: MemberId,
}

impl Fx {
    async fn new() -> Self {
        let db = TestDb::fresh().await;
        let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
            .expect("current time fits PostgreSQL precision");
        let clock = Arc::new(ManualClock::new(now));
        let member = MemberId(new_id());
        let actor = Actor::Owner(member);
        let project = create_project_with_default_workflow(
            &db.app,
            clock.as_ref(),
            "intake-worker",
            "Intake worker",
            &actor,
        )
        .await
        .expect("seed the project");
        let board = PgTaskBoard::new(db.app.clone(), clock.clone());
        let store: Arc<dyn TaskIntakeStore> =
            Arc::new(PgTaskIntakeStore::new(db.app.clone(), clock.clone()));
        Self {
            _db: db,
            clock,
            board,
            store,
            project,
            member,
        }
    }

    fn scope(&self, task: TaskId) -> TaskScope {
        TaskScope {
            project: self.project,
            task,
        }
    }

    fn owner(&self, task: TaskId) -> OwnerScope {
        OwnerScope {
            scope: self.scope(task),
            member: self.member,
        }
    }

    fn worker(&self, analyst: Arc<dyn TaskAnalyst>) -> TaskIntakeWorker {
        TaskIntakeWorker::new(self.store.clone(), analyst)
    }

    async fn submit(&self, text: &str) -> olympus_app::tasks::IntakeReceipt {
        self.store
            .submit(
                self.project,
                self.member,
                new_id(),
                text.into(),
                "en".into(),
            )
            .await
            .expect("submit free text")
    }

    async fn intake(&self, task: TaskId) -> olympus_app::tasks::IntakeView {
        self.store
            .read(self.owner(task))
            .await
            .expect("read the intake")
    }

    async fn task(&self, task: TaskId) -> olympus_app::tasks::TaskView {
        self.board
            .get(self.project, task)
            .await
            .expect("read the task")
            .expect("the task exists")
    }

    /// The draft still has the revision and brief it had before the analysis ran.
    async fn assert_draft_intact(&self, task: TaskId, before: &olympus_app::tasks::TaskView) {
        let now = self.task(task).await;
        assert_eq!(now.state, TaskState::Draft);
        assert_eq!(now.revision, before.revision);
        assert_eq!(now.brief, before.brief);
    }
}

/// An analyst result that asks one question and patches nothing.
fn question_output(question: &str) -> AnalystOutput {
    AnalystOutput {
        schema_version: 1,
        patch: BriefPatch::default(),
        question: Some(question.into()),
    }
}

/// An analyst result that completes the brief, with no question.
fn complete_output() -> AnalystOutput {
    AnalystOutput {
        schema_version: 1,
        patch: BriefPatch {
            title: None,
            notes: None,
            expected_result: Some("Login works on mobile".into()),
            acceptance_criteria: Some(vec!["Sign-in shows the dashboard".into()]),
        },
        question: None,
    }
}

#[tokio::test]
async fn free_text_worker_handles_question_and_reply() {
    let fx = Fx::new().await;
    let receipt = fx
        .submit("Fix login\nUsers see a blank page after sign in.")
        .await;
    let task = receipt.task.id;
    let analyst = ScriptedAnalyst::with(vec![
        Ok(question_output("Which users are blocked?")),
        Ok(complete_output()),
    ]);
    let worker = fx.worker(analyst.clone());

    let first_job = receipt.intake.active_job.as_ref().expect("queued").id;
    assert_eq!(
        worker.run_once().await.expect("run the first analysis"),
        RunOnce::Completed(olympus_app::tasks::JobAttempt {
            job_id: first_job,
            attempt: 1,
        })
    );
    let asked = fx.intake(task).await;
    assert_eq!(asked.status, IntakeStatus::AwaitingReply);
    assert_eq!(asked.threads.len(), 1);
    let thread = &asked.threads[0];
    assert_eq!(thread.state, ThreadState::Open);
    let question = thread.messages.last().expect("the question is stored");
    assert_eq!(question.author_kind, AuthorKind::Analyst);
    assert_eq!(question.text, "Which users are blocked?");
    assert_eq!(fx.task(task).await.revision, 1);

    let reply = fx
        .store
        .reply(
            fx.owner(task),
            thread.id,
            new_id(),
            "Everyone on mobile.".into(),
        )
        .await
        .expect("reply to the question");
    assert_eq!(
        worker.run_once().await.expect("run the follow-up analysis"),
        RunOnce::Completed(olympus_app::tasks::JobAttempt {
            job_id: reply.job_id,
            attempt: 1,
        })
    );

    let answered = fx.task(task).await;
    assert_eq!(answered.id, task, "the reply revises the same task");
    assert_eq!(answered.revision, 2);
    assert_eq!(answered.brief["expected_result"], "Login works on mobile");
    let intake = fx.intake(task).await;
    assert_eq!(
        intake.threads.len(),
        1,
        "the reply stays in the same thread"
    );
    assert_eq!(intake.threads[0].messages.len(), 2);
    assert_eq!(intake.changes.len(), 1);
    assert_eq!(intake.changes[0].job_id, reply.job_id);
    assert_eq!(intake.changes[0].revision, 2);
    let seen = analyst.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[1].messages.last().map(|m| m.text.as_str()),
        Some("Everyone on mobile.")
    );
}

#[tokio::test]
async fn free_text_worker_accepts_complete_brief() {
    let fx = Fx::new().await;
    let original = "Fix login\nUsers see a blank page after sign in.";
    let receipt = fx.submit(original).await;
    let task = receipt.task.id;
    let job = receipt.intake.active_job.as_ref().expect("queued").id;
    let analyst = ScriptedAnalyst::with(vec![Ok(complete_output())]);

    assert_eq!(
        fx.worker(analyst.clone())
            .run_once()
            .await
            .expect("run the analysis"),
        RunOnce::Completed(olympus_app::tasks::JobAttempt {
            job_id: job,
            attempt: 1,
        })
    );

    let intake = fx.intake(task).await;
    assert_eq!(intake.status, IntakeStatus::BriefReady);
    assert!(
        intake
            .threads
            .iter()
            .all(|thread| thread.state != ThreadState::Open),
        "a complete brief opens no question"
    );
    assert!(
        intake
            .threads
            .iter()
            .flat_map(|thread| &thread.messages)
            .all(|message| message.author_kind == AuthorKind::Owner),
        "the analyst posts no message"
    );
    let completed = fx.task(task).await;
    assert_eq!(completed.revision, 2);
    assert_eq!(completed.brief["expected_result"], "Login works on mobile");
    assert_eq!(intake.changes.len(), 1);
    assert_eq!(intake.changes[0].job_id, job);
    assert_eq!(analyst.seen().len(), 1);
}

#[tokio::test]
async fn free_text_worker_rejects_bad_result_and_times_out() {
    // An unknown key is rejected at the adapter's parse boundary.
    assert_eq!(
        parse_analyst_output(r#"{"schema_version":1,"patch":{},"question":null,"extra":true}"#),
        Err(FailureCode::InvalidOutput)
    );
    assert!(parse_analyst_output(r#"{"schema_version":1,"patch":{},"question":"Who?"}"#).is_ok());

    let fx = Fx::new().await;
    let receipt = fx.submit("Fix login").await;
    let task = receipt.task.id;
    let before = fx.task(task).await;
    let job = receipt.intake.active_job.as_ref().expect("queued").id;

    // An empty patch with no question leaves the brief incomplete.
    let invalid = AnalystOutput {
        schema_version: 1,
        patch: BriefPatch::default(),
        question: None,
    };
    let worker = fx.worker(ScriptedAnalyst::with(vec![Ok(invalid)]));
    assert_eq!(
        worker
            .run_once()
            .await
            .expect("the worker records the failure"),
        RunOnce::Failed(FailureCode::InvalidOutput)
    );
    let failed = fx.intake(task).await;
    assert_eq!(failed.status, IntakeStatus::Failed);
    assert_eq!(
        failed
            .active_job
            .as_ref()
            .and_then(|active| active.failure_code),
        Some(FailureCode::InvalidOutput)
    );
    fx.assert_draft_intact(task, &before).await;

    let retry = fx
        .store
        .retry(fx.owner(task), job, 1)
        .await
        .expect("retry the failed analysis");
    assert_eq!(retry.attempt, 2);

    // A silent adapter is cut off by the worker deadline.
    let slow = fx
        .worker(Arc::new(SilentAnalyst))
        .with_deadline(StdDuration::from_millis(50));
    assert_eq!(
        slow.run_once()
            .await
            .expect("the deadline ends the attempt"),
        RunOnce::Failed(FailureCode::Timeout)
    );
    let timed_out = fx.intake(task).await;
    assert_eq!(timed_out.status, IntakeStatus::Failed);
    assert_eq!(
        timed_out
            .active_job
            .as_ref()
            .and_then(|active| active.failure_code),
        Some(FailureCode::Timeout)
    );
    fx.assert_draft_intact(task, &before).await;
}

#[tokio::test]
async fn free_text_worker_uses_captured_input() {
    let fx = Fx::new().await;
    let original = "  Fix login\nUsers see a blank page after sign in.  ";
    let receipt = fx.submit(original).await;
    let task = receipt.task.id;
    let analyst = ScriptedAnalyst::with(vec![Ok(question_output("Which users are blocked?"))]);

    fx.worker(analyst.clone())
        .run_once()
        .await
        .expect("run the first analysis");
    let first = analyst.seen();
    assert_eq!(first.len(), 1);
    assert_eq!(
        first[0].source_text, original,
        "the captured text is unchanged"
    );
    assert!(
        first[0].messages.is_empty(),
        "no conversation before the first analysis"
    );

    let thread = fx.intake(task).await.threads[0].id;
    fx.store
        .reply(fx.owner(task), thread, new_id(), "Only on mobile.".into())
        .await
        .expect("reply to the question");

    // The follow-up job carries the conversation up to its own cutoff.
    let claim = fx
        .store
        .claim_next()
        .await
        .expect("claim the follow-up")
        .expect("the follow-up is queued");
    assert_eq!(claim.input.source_text, original);
    assert_eq!(claim.input.messages.len(), 2);
    assert_eq!(claim.input.messages[0].author_kind, AuthorKind::Analyst);
    assert_eq!(claim.input.messages[1].author_kind, AuthorKind::Owner);

    // The lease runs out before the adapter answers, so the late result is discarded.
    fx.clock.advance(Duration::seconds(91));
    assert_eq!(fx.store.expire_leases().await.expect("expire the lease"), 1);
    fx.store
        .complete(claim.scope, claim.attempt, claim.lease, complete_output())
        .await
        .expect("a stale result is a no-op");

    let intake = fx.intake(task).await;
    assert_eq!(intake.status, IntakeStatus::Failed);
    assert_eq!(
        intake
            .active_job
            .as_ref()
            .and_then(|active| active.failure_code),
        Some(FailureCode::LeaseExpired)
    );
    let unchanged = fx.task(task).await;
    assert_eq!(unchanged.revision, 1);
    assert_eq!(unchanged.brief["expected_result"], "");
    assert!(intake.changes.is_empty());
}
