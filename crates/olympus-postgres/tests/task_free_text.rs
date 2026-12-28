//! AC-16 free-text task intake on a disposable PostgreSQL (portfolio-expansion T17).

// reason: test code may read the wall clock
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use futures::future::join_all;
use olympus_app::tasks::{
    ClaimedAnalysis, IntakeReceipt, IntakeView, OwnerScope, ProposalAction, TaskBoard, TaskError,
    TaskIntakeStore, TaskScope,
};
use olympus_domain::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId, TaskId},
    tasks::{
        AnalystOutput, AuthorKind, Brief, BriefPatch, FailureCode, IntakeStatus, TaskState,
        ThreadState,
    },
};
use olympus_postgres::{
    PgTaskBoard, PgTaskIntakeStore, workflow::seed::create_project_with_default_workflow,
};
use olympus_testkit::{ManualClock, TestDb, new_id};
use serde_json::json;

/// One project with an owner, a task store and a task board on a clean database.
struct Fx {
    db: TestDb,
    clock: Arc<ManualClock>,
    board: PgTaskBoard,
    store: PgTaskIntakeStore,
    project: ProjectId,
    member: MemberId,
    actor: Actor,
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
            "intake",
            "Intake",
            &actor,
        )
        .await
        .expect("seed the project");
        let board = PgTaskBoard::new(db.app.clone(), clock.clone());
        let store = PgTaskIntakeStore::new(db.app.clone(), clock.clone());
        Self {
            db,
            clock,
            board,
            store,
            project,
            member,
            actor,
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

    async fn submit(&self, text: &str) -> IntakeReceipt {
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

    async fn intake(&self, task: TaskId) -> IntakeView {
        self.store
            .read(self.owner(task))
            .await
            .expect("read the intake")
    }

    async fn view(&self, task: TaskId) -> olympus_app::tasks::TaskView {
        self.board
            .get(self.project, task)
            .await
            .expect("read the task")
            .expect("the task exists")
    }

    async fn edit(
        &self,
        task: TaskId,
        revision: i32,
        title: &str,
        brief: Brief,
    ) -> olympus_app::tasks::TaskView {
        self.board
            .edit(self.project, task, revision, title, brief, &self.actor)
            .await
            .expect("owner edit")
    }

    async fn claim(&self) -> ClaimedAnalysis {
        self.store
            .claim_next()
            .await
            .expect("claim the queued analysis")
            .expect("an analysis is queued")
    }

    async fn count(&self, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT count(*) FROM olympus.{table}"))
            .fetch_one(&self.db.admin)
            .await
            .expect("count rows")
    }
}

/// An analyst result that patches the expected result and acceptance criteria.
fn analyst_output(expected: &str, criteria: &[&str], question: Option<&str>) -> AnalystOutput {
    AnalystOutput {
        schema_version: 1,
        patch: BriefPatch {
            title: None,
            notes: None,
            expected_result: Some(expected.into()),
            acceptance_criteria: Some(criteria.iter().map(|item| (*item).to_owned()).collect()),
        },
        question: question.map(str::to_owned),
    }
}

#[tokio::test]
async fn free_text_submission_is_idempotent() {
    let fx = Fx::new().await;
    let key = new_id();
    let original = "  Fix login\nUsers see a blank page after sign in.  ";

    let first = fx
        .store
        .submit(fx.project, fx.member, key, original.into(), "en".into())
        .await
        .expect("submit free text");
    assert_eq!(first.task.revision, 1);
    assert_eq!(first.task.state, TaskState::Draft);
    assert_eq!(first.task.title, "Fix login");
    assert_eq!(first.intake.source_text, original);
    assert_eq!(first.intake.status, IntakeStatus::Processing);
    let job = first
        .intake
        .active_job
        .as_ref()
        .expect("the initial analysis is queued")
        .id;
    assert_eq!(fx.count("task").await, 1);
    assert_eq!(fx.count("task_intake").await, 1);
    assert_eq!(fx.count("task_intake_job").await, 1);

    let replay = fx
        .store
        .submit(fx.project, fx.member, key, original.into(), "en".into())
        .await
        .expect("replay the same submission");
    assert_eq!(replay.task.id, first.task.id);
    assert_eq!(replay.intake.active_job.map(|active| active.id), Some(job));
    assert_eq!(fx.count("task").await, 1);
    assert_eq!(fx.count("task_intake_job").await, 1);

    let changed = fx
        .store
        .submit(
            fx.project,
            fx.member,
            key,
            "Something else".into(),
            "en".into(),
        )
        .await;
    assert!(matches!(changed, Err(TaskError::IntakeConflict)));

    let stored = fx.intake(first.task.id).await;
    assert_eq!(stored.source_text, original);
    assert_eq!(fx.count("task").await, 1);
    assert_eq!(fx.count("task_intake_job").await, 1);
}

#[tokio::test]
async fn free_text_result_and_mention_are_atomic() {
    let fx = Fx::new().await;
    let task = fx.submit("Reset password").await.task.id;

    let claim = fx.claim().await;
    assert_eq!(claim.input.source_text, "Reset password");
    let output = analyst_output(
        "Users can reset a forgotten password",
        &["Reset email arrives"],
        Some("Which email provider should send it?"),
    );
    fx.store
        .complete(claim.scope, claim.attempt, claim.lease, output.clone())
        .await
        .expect("complete the analysis");

    let stored = fx.view(task).await;
    assert_eq!(stored.revision, 2);
    assert_eq!(
        stored.brief["expected_result"],
        "Users can reset a forgotten password"
    );

    let intake = fx.intake(task).await;
    assert_eq!(intake.status, IntakeStatus::AwaitingReply);
    assert_eq!(intake.threads.len(), 1);
    assert_eq!(intake.threads[0].state, ThreadState::Open);
    let messages = &intake.threads[0].messages;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].author_kind, AuthorKind::Analyst);
    assert_eq!(messages[0].author_id, None);
    assert_eq!(messages[0].text, "Which email provider should send it?");
    assert_eq!(intake.changes.len(), 1);
    assert_eq!(intake.changes[0].revision, 2);

    let mentions = fx
        .store
        .unread_mentions(fx.project, fx.member)
        .await
        .expect("read the mention feed");
    assert_eq!(mentions.len(), 1);
    assert_eq!(mentions[0].task_id, task);
    assert_eq!(mentions[0].message_id, messages[0].id);

    // A replayed result and a late failure on the same lease create nothing new.
    fx.store
        .complete(claim.scope, claim.attempt, claim.lease, output)
        .await
        .expect("replay the result");
    fx.store
        .fail(
            claim.scope,
            claim.attempt,
            claim.lease,
            FailureCode::Timeout,
        )
        .await
        .expect("late failure on a finished lease");
    assert_eq!(fx.view(task).await.revision, 2);
    assert_eq!(fx.count("task_intake_message").await, 1);
    assert_eq!(fx.count("task_intake_mention").await, 1);

    fx.store
        .read_mention(fx.project, fx.member, mentions[0].id)
        .await
        .expect("mark the mention read");
    fx.store
        .read_mention(fx.project, fx.member, mentions[0].id)
        .await
        .expect("mark the mention read again");
    assert!(
        fx.store
            .unread_mentions(fx.project, fx.member)
            .await
            .expect("read the mention feed")
            .is_empty()
    );
}

#[tokio::test]
async fn free_text_reply_and_conflict_preserve_owner_edits() {
    let fx = Fx::new().await;
    let task = fx.submit("Reset password").await.task.id;

    let first = fx.claim().await;
    fx.store
        .complete(
            first.scope,
            first.attempt,
            first.lease,
            analyst_output(
                "Reset works",
                &["Reset email arrives"],
                Some("Which channel?"),
            ),
        )
        .await
        .expect("first result");

    let thread = fx.intake(task).await.threads[0].id;
    let reply_key = new_id();
    let reply = fx
        .store
        .reply(fx.owner(task), thread, reply_key, "Use email".into())
        .await
        .expect("owner replies in the open thread");
    assert_eq!(reply.message.author_kind, AuthorKind::Owner);
    assert_eq!(reply.message.author_id, Some(fx.member.0));
    assert_eq!(reply.message.text, "Use email");

    // Replaying the same key returns the original message and job; a changed body is refused.
    let replay = fx
        .store
        .reply(fx.owner(task), thread, reply_key, "Use email".into())
        .await
        .expect("replaying the reply returns the original");
    assert_eq!(replay.message.id, reply.message.id);
    assert_eq!(replay.job_id, reply.job_id);
    let changed = fx
        .store
        .reply(fx.owner(task), thread, reply_key, "Use SMS".into())
        .await;
    assert!(matches!(changed, Err(TaskError::IntakeConflict)));
    assert_eq!(fx.count("task_intake_message").await, 2);
    assert_eq!(fx.count("task_intake_job").await, 2);

    // An unrelated owner edit lands while the reply is being analysed.
    let edited = fx
        .edit(
            task,
            2,
            "Reset password page",
            Brief {
                expected_result: "Reset works".into(),
                acceptance_criteria: vec!["Reset email arrives".into()],
                notes: "Owner note".into(),
                ..Brief::default()
            },
        )
        .await;
    assert_eq!(edited.revision, 3);

    let second = fx.claim().await;
    assert_eq!(second.attempt.job_id, reply.job_id);
    fx.store
        .complete(
            second.scope,
            second.attempt,
            second.lease,
            analyst_output(
                "Reset works via email",
                &["Reset email arrives"],
                Some("Any SMS fallback?"),
            ),
        )
        .await
        .expect("reply result");

    let merged = fx.view(task).await;
    assert_eq!(merged.title, "Reset password page");
    assert_eq!(merged.brief["notes"], "Owner note");
    assert_eq!(merged.brief["expected_result"], "Reset works via email");
    let current = merged.revision;

    // The owner and the analyst now change the same field.
    fx.store
        .reply(fx.owner(task), thread, new_id(), "Actually SMS".into())
        .await
        .expect("reply in the still open thread");
    let overlap = fx.claim().await;
    fx.edit(
        task,
        current,
        "Reset password page",
        Brief {
            expected_result: "Owner wants SMS".into(),
            acceptance_criteria: vec!["Reset email arrives".into()],
            notes: "Owner note".into(),
            ..Brief::default()
        },
    )
    .await;
    fx.store
        .complete(
            overlap.scope,
            overlap.attempt,
            overlap.lease,
            analyst_output("Reset via email", &["Reset email arrives"], None),
        )
        .await
        .expect("conflicting result is held for review");

    let held = fx.view(task).await;
    assert_eq!(held.brief["expected_result"], "Owner wants SMS");
    assert_eq!(held.revision, current + 1);
    let intake = fx.intake(task).await;
    assert_eq!(intake.status, IntakeStatus::ReviewRequired);
    let proposal = intake.proposal.expect("the conflict has one proposal");
    assert_eq!(proposal.expected_revision, current + 1);
    assert!(
        proposal.fields.iter().any(
            |field| field.field == "expected_result" && field.after == json!("Reset via email")
        )
    );

    let stale = fx
        .store
        .resolve_proposal(fx.owner(task), proposal.id, ProposalAction::Apply, current)
        .await;
    assert!(matches!(
        stale,
        Err(TaskError::StaleRevision { current: revision }) if revision == current + 1
    ));
    assert_eq!(
        fx.view(task).await.revision,
        current + 1,
        "a refused stale Apply leaves the task revision unchanged"
    );

    // The owner edits acceptance criteria, which the held proposal does not list.
    fx.edit(
        task,
        current + 1,
        "Reset password page",
        Brief {
            expected_result: "Owner wants SMS".into(),
            acceptance_criteria: vec!["Reset email arrives".into(), "SMS arrives".into()],
            notes: "Owner note".into(),
            ..Brief::default()
        },
    )
    .await;

    let applied = fx
        .store
        .resolve_proposal(
            fx.owner(task),
            proposal.id,
            ProposalAction::Apply,
            current + 2,
        )
        .await
        .expect("apply at the fresh revision");
    assert!(applied.intake.proposal.is_none());
    let after = fx.view(task).await;
    assert_eq!(after.revision, current + 3);
    assert_eq!(after.brief["expected_result"], "Reset via email");
    assert_eq!(
        after.brief["acceptance_criteria"],
        json!(["Reset email arrives", "SMS arrives"])
    );
    assert_eq!(after.brief["notes"], "Owner note");

    let applied_change = fx
        .intake(task)
        .await
        .changes
        .into_iter()
        .find(|change| change.revision == current + 3)
        .expect("apply records its change at the new revision");
    assert_eq!(applied_change.fields.len(), 1);
    let field = &applied_change.fields[0];
    assert_eq!(field.field, "expected_result");
    assert_eq!(field.before, json!("Owner wants SMS"));
    assert_eq!(field.after, json!("Reset via email"));
}

#[tokio::test]
async fn free_text_leaving_draft_supersedes_intake() {
    let fx = Fx::new().await;
    let task = fx.submit("Fix login").await.task.id;

    let first = fx.claim().await;
    fx.store
        .complete(
            first.scope,
            first.attempt,
            first.lease,
            analyst_output(
                "Login works",
                &["Valid password logs in"],
                Some("Which browsers?"),
            ),
        )
        .await
        .expect("first result with an open question");

    let thread = fx.intake(task).await.threads[0].id;
    fx.store
        .reply(fx.owner(task), thread, new_id(), "Chrome only".into())
        .await
        .expect("reply starts a follow-up analysis");
    let late = fx.claim().await;
    let owner_rev = fx.view(task).await.revision;
    fx.edit(
        task,
        owner_rev,
        "Fix login",
        Brief {
            expected_result: "Owner wording".into(),
            acceptance_criteria: vec!["Valid password logs in".into()],
            ..Brief::default()
        },
    )
    .await;
    fx.store
        .complete(
            late.scope,
            late.attempt,
            late.lease,
            analyst_output("Analyst wording", &["Valid password logs in"], None),
        )
        .await
        .expect("conflicting result creates a proposal");
    let before_queue = fx.intake(task).await;
    assert!(before_queue.proposal.is_some());
    assert_eq!(before_queue.status, IntakeStatus::ReviewRequired);

    let queued = fx
        .board
        .queue(fx.project, task, 3, None, &fx.actor)
        .await
        .expect("owner queues the task, which leaves draft");
    assert_eq!(queued.state, TaskState::Backlog);

    let closed = fx.intake(task).await;
    assert_eq!(closed.status, IntakeStatus::Closed);
    assert!(closed.proposal.is_none());
    assert!(
        closed
            .threads
            .iter()
            .all(|thread| thread.state == ThreadState::Resolved)
    );
    assert!(
        fx.store
            .claim_next()
            .await
            .expect("claim after draft departure")
            .is_none()
    );

    // A worker that still holds the old lease cannot mutate the task.
    fx.store
        .complete(
            late.scope,
            late.attempt,
            late.lease,
            analyst_output("Late wording", &["Late criterion"], None),
        )
        .await
        .expect("a late result is accepted as a no-op");
    let final_task = fx.view(task).await;
    assert_eq!(final_task.revision, queued.revision);
    assert_eq!(final_task.brief["expected_result"], "Owner wording");
    assert_eq!(final_task.title, "Fix login");
}

#[tokio::test]
async fn free_text_job_claim_and_retry_are_fenced() {
    let fx = Fx::new().await;
    let receipt = fx.submit("Export invoices").await;
    let task = receipt.task.id;
    let job = receipt
        .intake
        .active_job
        .as_ref()
        .expect("the initial analysis is queued")
        .id;

    // Eight concurrent claims on one queued job yield exactly one lease.
    let claims = join_all((0..8).map(|_| fx.store.claim_next())).await;
    let won: Vec<ClaimedAnalysis> = claims
        .into_iter()
        .filter_map(|claim| claim.expect("claim the queued analysis"))
        .collect();
    assert_eq!(won.len(), 1);
    let first = &won[0];
    assert_eq!(first.attempt.attempt, 1);

    // The lease expires after 90 seconds, and the late result cannot publish.
    fx.clock.advance(Duration::seconds(91));
    assert_eq!(fx.store.expire_leases().await.expect("expire leases"), 1);
    fx.store
        .complete(
            first.scope,
            first.attempt,
            first.lease,
            analyst_output("Late export", &["Late criterion"], None),
        )
        .await
        .expect("a late result on an expired lease is a no-op");
    assert_eq!(fx.view(task).await.revision, 1);
    let failed = fx.intake(task).await;
    assert_eq!(failed.status, IntakeStatus::Failed);
    let active = failed.active_job.expect("the failed job stays visible");
    assert_eq!(active.id, job);
    assert_eq!(active.failure_code, Some(FailureCode::LeaseExpired));

    // Concurrent retries with the same expected attempt return one new attempt.
    let retries = join_all((0..4).map(|_| fx.store.retry(fx.owner(task), job, 1))).await;
    for retry in retries {
        let attempt = retry.expect("retry the failed analysis");
        assert_eq!(attempt.job_id, job);
        assert_eq!(attempt.attempt, 2);
    }
    assert_eq!(fx.count("task_intake_job").await, 1);
    assert_eq!(
        fx.intake(task)
            .await
            .active_job
            .map(|active| active.attempt),
        Some(2)
    );

    // An attempt two behind the current one is refused.
    let stale_retry = fx.store.retry(fx.owner(task), job, 0).await;
    assert!(matches!(stale_retry, Err(TaskError::IntakeConflict)));

    // Concurrent claims on the new attempt again yield exactly one lease.
    let second_claims = join_all((0..4).map(|_| fx.store.claim_next())).await;
    let second_won: Vec<ClaimedAnalysis> = second_claims
        .into_iter()
        .filter_map(|claim| claim.expect("claim the retried analysis"))
        .collect();
    assert_eq!(second_won.len(), 1);
    let second = &second_won[0];
    assert_eq!(second.attempt.attempt, 2);
    assert_ne!(second.lease, first.lease);

    // The expired lease stays fenced off; the current lease publishes.
    fx.store
        .complete(
            first.scope,
            first.attempt,
            first.lease,
            analyst_output("Late export", &["Late criterion"], None),
        )
        .await
        .expect("the stale lease is a no-op");
    assert_eq!(fx.view(task).await.revision, 1);
    fx.store
        .complete(
            second.scope,
            second.attempt,
            second.lease,
            analyst_output("Export invoices as CSV", &["CSV file downloads"], None),
        )
        .await
        .expect("the current lease publishes");
    let published = fx.view(task).await;
    assert_eq!(published.revision, 2);
    assert_eq!(published.brief["expected_result"], "Export invoices as CSV");
}
