//! Crash points, second workers and the Oracle step of the agent steps. Each case counts the
//! Jobs, because each Job is paid.

use std::collections::BTreeSet;

use olympus_app::worktrees::roles::HeadLimits;
use olympus_domain::{
    agent_contract::{TaskEnvelope, ToolName},
    evidence::ExitKind,
    workflow::{failure::FailureClass, roles::Role, step_result::StepResult},
};
use serde_json::{Value, json};
use sqlx::Row;

use crate::{
    cluster::{Act, BUNDLE_MEDIA, BUNDLE_NAME, End, RESULT_NAME, Upload, finding},
    support::{
        COMMANDS, DEVELOPER_PATH, Delivery, Limits, QA_PATH, Run, blocked, commit_file, git,
        profile_instructions, stop_at,
    },
};

fn transient(result: &StepResult) -> bool {
    matches!(
        result,
        StepResult::Failed {
            class: FailureClass::Transient,
            ..
        }
    )
}

fn out_of_scope(title: &str) -> Value {
    finding(
        "out_of_scope",
        "info",
        "Found on the way.",
        json!({"title": title, "description": "Not part of this task."}),
    )
}

async fn links(delivery: &Delivery, run: Run) -> (i64, i64) {
    let count = async |sql: &str| -> i64 {
        sqlx::query_scalar(sql)
            .bind(run.id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("count rows")
    };
    let links = count("SELECT count(*) FROM olympus.finding_link WHERE run_id = $1").await;
    let drafts = count(
        "SELECT count(*) FROM olympus.task t JOIN olympus.finding_link l ON l.linked_task_id = t.id \
         WHERE l.run_id = $1 AND t.lifecycle = 'draft'",
    )
    .await;
    (links, drafts)
}

#[tokio::test]
async fn stop_before_job_costs_nothing() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;

    let gate = delivery.faults.pin.arm();
    {
        let mut work = Box::pin(delivery.handle(&claim));
        stop_at(&gate, &mut work).await;
    }
    assert_eq!(delivery.jobs(run, Role::Developer), 0);
    assert!(delivery.job_rows(run, Role::Developer).await.is_empty());

    // The stopped attempt left its checkout dirty and locked.
    let worktree = delivery.worktree(run, Role::Developer).await;
    std::fs::write(worktree.path.join("stale.txt"), "left behind\n").expect("write a file");
    let git_dir = git(&worktree.path, &["rev-parse", "--absolute-git-dir"]);
    std::fs::write(format!("{git_dir}/index.lock"), "").expect("lock the index");

    delivery.lose_leases().await;
    let next = delivery.claim(run).await;
    assert_eq!(next.node_key, "developer");
    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    assert_eq!(delivery.job_rows(run, Role::Developer).await, ["succeeded"]);
    let heads = delivery.heads(run, Role::Developer).await;
    assert_eq!(heads.len(), 1);
    let changed = git(
        &delivery.world.mirror_dir(),
        &["diff", "--name-only", &delivery.world.main, &heads[0]],
    );
    assert_eq!(changed, DEVELOPER_PATH);
}

#[tokio::test]
async fn stop_during_job_replaces_it() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;

    delivery
        .cluster
        .script(Role::Developer, Act::ending(End::Hang));
    {
        let mut work = Box::pin(delivery.handle(&claim));
        tokio::select! {
            _ = &mut work => panic!("the hanging Job ended the step"),
            () = delivery.cluster.hanging() => {}
        }
    }
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    assert_eq!(delivery.job_rows(run, Role::Developer).await, ["open"]);
    let first = delivery.cluster.seen(run.id, Role::Developer)[0]
        .job_name
        .clone();

    delivery.lose_leases().await;
    let next = delivery.claim(run).await;
    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert!(delivery.cluster.was_deleted(&first));
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    assert_eq!(
        delivery.job_rows(run, Role::Developer).await,
        ["deleted", "succeeded"]
    );
    assert_eq!(delivery.heads(run, Role::Developer).await.len(), 1);
}

#[tokio::test]
async fn crash_between_import_and_record() {
    let delivery = Delivery::new().await;

    // The branch moved, the head was not recorded.
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    let gate = delivery.faults.record_head.arm();
    {
        let mut work = Box::pin(delivery.handle(&claim));
        stop_at(&gate, &mut work).await;
    }
    let moved = delivery.branch_tip(run, Role::Developer).await;
    assert_ne!(moved, delivery.world.main);
    assert!(delivery.heads(run, Role::Developer).await.is_empty());

    delivery.lose_leases().await;
    let next = delivery.claim(run).await;
    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    let seen = delivery.cluster.seen(run.id, Role::Developer);
    assert_eq!(seen[1].envelope.resume_sha.as_deref(), Some(moved.as_str()));
    let heads = delivery.heads(run, Role::Developer).await;
    assert_eq!(heads.len(), 2);
    assert_eq!(heads[0], moved);

    // A head that breaks the scope of the role is refused before a Job is paid.
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    let worktree = delivery.worktree(run, Role::Developer).await;
    commit_file(&worktree.path, QA_PATH, "#[test]\nfn weaker() {}\n");

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, blocked("scope_violation"));
    assert_eq!(delivery.jobs(run, Role::Developer), 0);
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
    delivery.assert_nothing_to_claim(run).await;

    // So is a head over the limits.
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    let worktree = delivery.worktree(run, Role::Developer).await;
    commit_file(&worktree.path, DEVELOPER_PATH, "pub fn feature() {}\n");
    let limits = Limits {
        head: Some(HeadLimits {
            max_tree_entries: 100_000,
            max_inflated_bytes: 1,
        }),
        ..Limits::default()
    };

    let outcome = {
        use olympus_app::delivery::StepHandler;
        delivery.steps_with(limits).handle(&claim).await
    };

    assert_eq!(outcome.result, blocked("untrusted_result"));
    assert_eq!(delivery.jobs(run, Role::Developer), 0);
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
}

#[tokio::test]
async fn crash_after_job_success_retries_once() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;

    // A document that exists is not made again.
    for (node, role, table) in [
        ("context", Role::Explorer, "olympus.context_pack"),
        ("analysis", Role::Analyst, "olympus.analyst_brief"),
    ] {
        let claim = delivery.claim(run).await;
        assert_eq!(claim.node_key, node);
        // The step ran to its end, its receipt was never committed.
        let lost = delivery.handle(&claim).await;
        assert_eq!(lost.result, StepResult::Succeeded, "{node}");
        delivery.lose_leases().await;

        let next = delivery.claim(run).await;
        assert_eq!(next.node_key, node);
        let outcome = delivery.step(&next).await;

        assert_eq!(outcome.result, StepResult::Succeeded, "{node}");
        assert_eq!(delivery.jobs(run, role), 1, "{node}");
        let documents: i64 =
            sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE run_id = $1"))
                .bind(run.id.as_uuid())
                .fetch_one(&delivery.world.db.admin)
                .await
                .expect("count documents");
        assert_eq!(documents, 1, "{node}");
    }

    let first = delivery.claim(run).await;
    let second = delivery.claim(run).await;
    let (developer, qa) = if first.node_key == "developer" {
        (first, second)
    } else {
        (second, first)
    };
    delivery.complete(&qa).await;
    for _ in 0..2 {
        delivery.cluster.script(
            Role::Developer,
            Act::work(|work| work.result["findings"] = json!([out_of_scope("Tidy the notes")])),
        );
    }
    let lost = delivery.handle(&developer).await;
    assert_eq!(lost.result, StepResult::Succeeded);
    delivery.lose_leases().await;
    let next = delivery.claim(run).await;
    assert_eq!(next.node_key, "developer");

    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    let heads = delivery.heads(run, Role::Developer).await;
    assert_eq!(heads.len(), 2);
    let seen = delivery.cluster.seen(run.id, Role::Developer);
    assert_eq!(seen[1].envelope.resume_sha.as_ref(), Some(&heads[0]));
    assert_eq!(links(&delivery, run).await, (1, 1));
    let after = delivery.claim(run).await;
    assert_eq!(after.node_key, "join_dev_qa");
}

#[tokio::test]
async fn stale_worker_writes_nothing() {
    let delivery = Delivery::new().await;
    let reporting = || {
        Act::work(|work| {
            work.result["findings"] = json!([finding("note", "warning", "A note.", json!({}))]);
        })
    };

    // Stale before it starts: the checkout of the live worker stays.
    let run = delivery.start_run().await;
    let stale = delivery.developer_claim(run).await;
    delivery.lose_leases().await;
    let live = delivery.claim(run).await;
    let worktree = delivery.worktree(run, Role::Developer).await;
    let marker = worktree.path.join("live-work.txt");
    std::fs::write(&marker, "of the live worker\n").expect("write a file");

    let outcome = delivery.handle(&stale).await;

    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert!(marker.exists(), "a stale worker removed the live checkout");
    assert_eq!(delivery.jobs(run, Role::Developer), 0);
    assert_eq!(delivery.step(&live).await.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);

    // Stale after its Job: nothing of the result is written.
    let run = delivery.start_run().await;
    let stale = delivery.developer_claim(run).await;
    delivery.cluster.script(Role::Developer, reporting());
    let gate = delivery.faults.record_client.arm();
    let live = {
        let mut work = Box::pin(delivery.handle(&stale));
        stop_at(&gate, &mut work).await;
        delivery.lose_leases().await;
        let live = delivery.claim(run).await;
        gate.release();
        let outcome = work.await;
        assert!(transient(&outcome.result), "{:?}", outcome.result);
        live
    };
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
    assert!(delivery.agent_findings(run).await.is_empty());
    assert_eq!(
        delivery.branch_tip(run, Role::Developer).await,
        delivery.world.main
    );
    assert_eq!(delivery.step(&live).await.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);

    // A head recorded between the check of the claim and the import blocks, and pays nothing.
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    let gate = delivery.faults.record_client.arm();
    let (outcome, other) = {
        let mut work = Box::pin(delivery.handle(&claim));
        stop_at(&gate, &mut work).await;
        let worktree = delivery.worktree(run, Role::Developer).await;
        let other = commit_file(&worktree.path, DEVELOPER_PATH, "pub fn other() {}\n");
        delivery.record_head(&worktree).await;
        gate.release();
        (work.await, other)
    };
    delivery.commit_outcome(&claim, &outcome).await;

    assert_eq!(outcome.result, blocked("untrusted_result"));
    assert_eq!(delivery.heads(run, Role::Developer).await, [other]);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    delivery.assert_nothing_to_claim(run).await;
}

/// A developer that reports a note and a follow-up.
fn reporting_a_follow_up() -> Act {
    Act::work(|work| {
        work.result["findings"] = json!([
            finding("note", "warning", "A note.", json!({})),
            out_of_scope("Tidy the notes"),
        ]);
    })
}

/// The findings of the attempt that reported the note and the follow-up, with its linked task.
async fn assert_report_kept(delivery: &Delivery, run: Run, attempt: uuid::Uuid) {
    let mut kept: Vec<String> = delivery
        .agent_findings(run)
        .await
        .into_iter()
        .filter(|found| found.attempt_id == Some(attempt))
        .map(|found| found.kind)
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        ["note", "out_of_scope"],
        "the report of the attempt is lost"
    );
    assert_eq!(links(delivery, run).await, (1, 1), "the follow-up is lost");
}

/// The report is stored before the work is taken: without it the branch does not move.
#[tokio::test]
async fn failed_result_write_leaves_the_branch_unmoved() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    delivery
        .cluster
        .script(Role::Developer, reporting_a_follow_up());
    *delivery.faults.lose_result.lock().expect("fault") = true;

    let outcome = delivery.step(&claim).await;

    assert!(transient(&outcome.result), "{:?}", outcome.result);
    assert_eq!(
        delivery.branch_tip(run, Role::Developer).await,
        delivery.world.main,
        "the branch moved without the report"
    );
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
    assert!(delivery.agent_findings(run).await.is_empty());

    let next = delivery.claim(run).await;
    assert_eq!(next.node_key, "developer");
    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    assert_eq!(delivery.heads(run, Role::Developer).await.len(), 1);
    let seen = delivery.cluster.seen(run.id, Role::Developer);
    assert_eq!(seen[1].envelope.resume_sha, None);
}

/// A failure after the report was stored keeps it, and the next Job is the only other one. It
/// starts from whatever the import had already taken.
#[tokio::test]
async fn failure_before_or_during_the_import_keeps_the_report() {
    let delivery = Delivery::new().await;
    for during in [false, true] {
        let run = delivery.start_run().await;
        let claim = delivery.developer_claim(run).await;
        delivery
            .cluster
            .script(Role::Developer, reporting_a_follow_up());
        let fault = if during {
            &delivery.faults.lose_head
        } else {
            &delivery.faults.lose_bundle
        };
        *fault.lock().expect("fault") = true;

        let outcome = delivery.step(&claim).await;

        assert!(transient(&outcome.result), "{:?}", outcome.result);
        assert_report_kept(&delivery, run, claim.attempt_id.as_uuid()).await;
        let tip = delivery.branch_tip(run, Role::Developer).await;
        assert_eq!(tip != delivery.world.main, during);
        assert!(delivery.heads(run, Role::Developer).await.is_empty());

        let next = delivery.claim(run).await;
        assert_eq!(next.node_key, "developer");
        let outcome = delivery.step(&next).await;

        assert_eq!(outcome.result, StepResult::Succeeded);
        assert_eq!(delivery.jobs(run, Role::Developer), 2);
        let seen = delivery.cluster.seen(run.id, Role::Developer);
        assert_eq!(seen[1].envelope.resume_sha, during.then_some(tip));
        assert!(!delivery.heads(run, Role::Developer).await.is_empty());
        assert_report_kept(&delivery, run, claim.attempt_id.as_uuid()).await;
        assert_eq!(delivery.claim(run).await.node_key, "join_dev_qa");
    }
}

/// The process stops after the branch moved: the report of that work is already stored.
#[tokio::test]
async fn stop_after_the_import_keeps_the_report() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    delivery
        .cluster
        .script(Role::Developer, reporting_a_follow_up());
    let gate = delivery.faults.record_head.arm();
    {
        let mut work = Box::pin(delivery.handle(&claim));
        stop_at(&gate, &mut work).await;
    }
    let tip = delivery.branch_tip(run, Role::Developer).await;
    assert_ne!(tip, delivery.world.main);

    assert_report_kept(&delivery, run, claim.attempt_id.as_uuid()).await;

    delivery.lose_leases().await;
    let next = delivery.claim(run).await;
    assert_eq!(delivery.step(&next).await.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
    let seen = delivery.cluster.seen(run.id, Role::Developer);
    assert_eq!(seen[1].envelope.resume_sha.as_ref(), Some(&tip));
    assert_report_kept(&delivery, run, claim.attempt_id.as_uuid()).await;
}

fn input_names(env: &TaskEnvelope) -> BTreeSet<String> {
    env.inputs.iter().map(|input| input.name.clone()).collect()
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[tokio::test]
async fn oracle_sees_verdict_and_evidence() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    // A file that an agent produces beside its result is not refused.
    delivery.cluster.script(
        Role::Developer,
        Act::uploads(|uploads| uploads.push(Upload::new("notes.md", "text/markdown", "notes"))),
    );
    let claim = delivery.claim_step(run, "oracle_review").await;
    let verdict = sqlx::query(
        "SELECT id, composed_commit_sha, evidence_artifact_id FROM olympus.verification_verdict \
         WHERE run_id = $1",
    )
    .bind(run.id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the verdict");
    let composed: String = verdict.get("composed_commit_sha");
    let evidence: uuid::Uuid = verdict.get("evidence_artifact_id");

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    let produced: BTreeSet<&str> = outcome
        .artifacts
        .iter()
        .map(|artifact| artifact.name.as_str())
        .collect();
    let transcript = format!("transcript-{}.jsonl", claim.attempt_id);
    assert_eq!(produced, BTreeSet::from([RESULT_NAME, transcript.as_str()]));

    let job = |role| {
        let seen = delivery.cluster.seen(run.id, role);
        assert_eq!(seen.len(), 1, "{role:?}");
        seen.into_iter().next().expect("one Job")
    };
    let oracle = job(Role::Oracle);
    let env = &oracle.envelope;
    assert_eq!(env.role, Role::Oracle);
    assert_eq!(env.resume_sha.as_ref(), Some(&composed));
    assert!(
        env.inputs
            .iter()
            .any(|input| input.artifact_id.as_uuid() == evidence),
        "the evidence is no input: {:?}",
        env.inputs
    );
    assert_eq!(env.inputs.len(), 3);
    assert!(!env.permitted_tools.contains(&ToolName::Edit));
    assert!(env.brief_id.is_some() && env.context_pack_id.is_some());

    // What every role was given.
    for (role, tests) in [
        (Role::Explorer, false),
        (Role::Analyst, false),
        (Role::Developer, true),
        (Role::Qa, true),
        (Role::Oracle, true),
    ] {
        let env = job(role).envelope;
        assert_eq!(env.envelope_id, env.attempt_id.as_uuid(), "{role:?}");
        assert_eq!(env.source_revision, delivery.world.main, "{role:?}");
        let commands: &[&str] = if tests { &COMMANDS } else { &[] };
        assert_eq!(env.test_commands, commands, "{role:?}");
        assert!(
            env.instructions.starts_with(&profile_instructions(role))
                && env.instructions.len() > profile_instructions(role).len(),
            "{role:?}: {}",
            env.instructions
        );
        assert!(env.agents_md.is_some(), "{role:?}");
        let bundle = env.workspace_bundle.expect("a workspace bundle");
        assert_eq!(bundle.name, "workspace.bundle", "{role:?}");
        let (step, attempt, media): (Option<uuid::Uuid>, Option<uuid::Uuid>, String) =
            sqlx::query_as(
                "SELECT step_id, attempt_id, media_type FROM olympus.artifact WHERE id = $1",
            )
            .bind(bundle.artifact_id.as_uuid())
            .fetch_one(&delivery.world.db.admin)
            .await
            .expect("the bundle");
        assert_eq!((step, attempt, media.as_str()), (None, None, BUNDLE_MEDIA));
    }
    let explorer = job(Role::Explorer);
    assert_eq!(input_names(&explorer.envelope), names(&["task.json"]));
    assert_eq!(explorer.envelope.context_pack_id, None);
    assert_eq!(explorer.envelope.brief_id, None);
    let task: Value = serde_json::from_slice(&explorer.inputs["task.json"]).expect("task.json");
    assert_eq!(task["schema_version"], 1);
    assert_eq!(task["task_id"], json!(run.task_id));
    assert_eq!(task["task_revision"], 1);
    assert_eq!(task["source_revision"], json!(delivery.world.main));
    assert_eq!(task["context_pack_id"], Value::Null);
    assert!(task["task"].is_object(), "{task}");
    let analyst = job(Role::Analyst);
    assert_eq!(analyst.envelope.inputs.len(), 2);
    assert!(analyst.inputs.contains_key("task.json"));
    for role in [Role::Developer, Role::Qa] {
        let env = job(role).envelope;
        assert_eq!(env.inputs.len(), 2, "{role:?}");
        assert!(!input_names(&env).contains("findings.json"), "{role:?}");
        assert_eq!(env.resume_sha, None, "{role:?}");
    }

    // A failed verdict is reviewed like a passing one.
    let run = delivery.start_run().await;
    delivery.runner.fail_next(ExitKind::TestFailed);
    let claim = delivery.claim_step(run, "oracle_review").await;
    let composed: String = sqlx::query_scalar(
        "SELECT composed_commit_sha FROM olympus.verification_verdict \
         WHERE run_id = $1 AND outcome = 'fail'",
    )
    .bind(run.id.as_uuid())
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("the failed verdict");
    assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
    let seen = delivery.cluster.seen(run.id, Role::Oracle);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].envelope.resume_sha.as_ref(), Some(&composed));

    // The heads moved after the verdict.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "oracle_review").await;
    let worktree = delivery.worktree(run, Role::Developer).await;
    commit_file(&worktree.path, DEVELOPER_PATH, "pub fn later() {}\n");
    delivery.record_head(&worktree).await;

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, blocked("verdict_not_current"));
    assert_eq!(delivery.jobs(run, Role::Oracle), 0);
    delivery.assert_nothing_to_claim(run).await;

    // The Oracle changes no code, so a bundle of it is not trusted.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "oracle_review").await;
    delivery.cluster.script(
        Role::Oracle,
        Act::uploads(|uploads| {
            uploads.push(Upload::new(BUNDLE_NAME, BUNDLE_MEDIA, "a bundle"));
        }),
    );

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, blocked("untrusted_result"));
    assert_eq!(delivery.jobs(run, Role::Oracle), 1);
    delivery.assert_nothing_to_claim(run).await;

    // The review is stored from the first attempt that gives a usable one, cleaned.
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "oracle_review").await;
    let review = |approved: Value, rationale: String| {
        Act::work(move |work| {
            work.result["data"] = json!({"qa_correction_review": {
                "approved": approved, "rationale": rationale
            }});
        })
    };
    delivery
        .cluster
        .script(Role::Oracle, review(json!("yes"), "r".repeat(20)));
    delivery
        .cluster
        .script(Role::Oracle, review(json!(true), "r".repeat(1001)));
    delivery.cluster.script(
        Role::Oracle,
        review(json!(true), "The checks were wrong\0 about it.".to_owned()),
    );
    let reviews = async || -> Vec<(bool, String, uuid::Uuid)> {
        sqlx::query_as(
            "SELECT approved, rationale, reviewer_attempt_id FROM olympus.qa_check_review \
             WHERE run_id = $1",
        )
        .bind(run.id.as_uuid())
        .fetch_all(&delivery.world.db.admin)
        .await
        .expect("read the reviews")
    };
    let mut current = claim;
    for _ in 0..2 {
        let outcome = delivery.handle(&current).await;
        assert_eq!(outcome.result, StepResult::Succeeded);
        assert!(reviews().await.is_empty());
        delivery.lose_leases().await;
        current = delivery.claim(run).await;
        assert_eq!(current.node_key, "oracle_review");
    }

    let outcome = delivery.step(&current).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(
        reviews().await,
        [(
            true,
            "The checks were wrong\u{fffd} about it.".to_owned(),
            current.attempt_id.as_uuid()
        )]
    );
    assert_eq!(delivery.jobs(run, Role::Oracle), 3);
}
