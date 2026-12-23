//! The review clarifications of pull request B (ARCH-42).

use olympus_domain::workflow::{failure::FailureClass, roles::Role, step_result::StepResult};
use serde_json::{Value, json};

use crate::{
    cluster::{Act, finding},
    support::{Delivery, Run, blocked, stop_at},
};

const MAX_TRANSCRIPT_LINES: usize = 200_000;

#[tokio::test]
async fn scratch_directory_is_created_before_every_use() {
    let delivery = Delivery::new().await;
    assert!(!delivery.scratch_root().exists());
    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    let remove = || {
        if delivery.scratch_root().exists() {
            std::fs::remove_dir_all(delivery.scratch_root()).expect("remove the scratch");
        }
    };

    // An orchestrator that restarted has no scratch directory when the checkout is bundled, and
    // it goes again while the Job runs, before the import.
    remove();
    let gate = delivery.faults.record_client.arm();
    let outcome = {
        let mut work = Box::pin(delivery.handle(&claim));
        stop_at(&gate, &mut work).await;
        remove();
        gate.release();
        work.await
    };

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    assert_eq!(delivery.heads(run, Role::Developer).await.len(), 1);
}

#[tokio::test]
async fn claim_lost_before_the_worktree_removal_keeps_it() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let stale = delivery.developer_claim(run).await;
    // The import of the stale worker fails after the fast-forward.
    *delivery.faults.lose_head.lock().expect("fault") = true;
    let gate = delivery.faults.record_head.arm();
    let (outcome, marker, live) = {
        let mut work = Box::pin(delivery.handle(&stale));
        stop_at(&gate, &mut work).await;
        delivery.lose_leases().await;
        let live = delivery.claim(run).await;
        // Stands for the checkout that the live worker now works in.
        let worktree = delivery.worktree(run, Role::Developer).await;
        let marker = worktree.path.join("live-work.txt");
        std::fs::write(&marker, "of the live worker\n").expect("write a file");
        gate.release();
        (work.await, marker, live)
    };

    assert!(
        matches!(
            outcome.result,
            StepResult::Failed {
                class: FailureClass::Transient,
                ..
            }
        ),
        "{:?}",
        outcome.result
    );
    assert!(marker.exists(), "a stale worker removed the live checkout");
    assert_eq!(delivery.step(&live).await.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 2);
}

async fn reviews(delivery: &Delivery, run: Run) -> Vec<(bool, uuid::Uuid)> {
    sqlx::query_as(
        "SELECT approved, reviewer_attempt_id FROM olympus.qa_check_review WHERE run_id = $1",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the reviews")
}

#[tokio::test]
async fn failed_oracle_result_does_not_take_the_review() {
    let delivery = Delivery::new().await;
    let run = delivery.start_run().await;
    let claim = delivery.claim_step(run, "oracle_review").await;
    let review = |status: &'static str, approved: bool| {
        Act::work(move |work| {
            work.result["status"] = json!(status);
            work.result["data"] = json!({"qa_correction_review": {
                "approved": approved, "rationale": "The checks of QA were read."
            }});
        })
    };
    delivery
        .cluster
        .script(Role::Oracle, review("failed", false));
    delivery
        .cluster
        .script(Role::Oracle, review("succeeded", true));

    // The blocker is recorded, the receipt is never committed.
    let outcome = delivery.handle(&claim).await;
    assert_eq!(outcome.result, blocked("agent_reported_failure"));
    assert_eq!(reviews(&delivery, run).await, []);
    delivery.lose_leases().await;
    let next = delivery.claim(run).await;
    assert_eq!(next.node_key, "oracle_review");

    let outcome = delivery.step(&next).await;

    assert_eq!(outcome.result, StepResult::Succeeded);
    assert_eq!(
        reviews(&delivery, run).await,
        [(true, next.attempt_id.as_uuid())]
    );
    assert_eq!(delivery.jobs(run, Role::Oracle), 2);
}

/// The stored object is the right one, so only a digest of the bytes that are read can tell.
#[tokio::test]
async fn bytes_changed_after_the_check_are_refused() {
    let delivery = Delivery::new().await;
    let swaps = [
        ("the agent result", "honest-summary", "forged-summary"),
        ("the transcript", "msg_02", "msg_01"),
    ];
    for (name, from, to) in swaps {
        let run = delivery.start_run().await;
        let claim = delivery.developer_claim(run).await;
        delivery.cluster.script(
            Role::Developer,
            Act::work(|work| {
                work.result["findings"] =
                    json!([finding("note", "warning", "honest-summary", json!({}))]);
            }),
        );
        *delivery.faults.swap.lock().expect("swap") = Some((from, to));

        let outcome = delivery.step(&claim).await;
        *delivery.faults.swap.lock().expect("swap") = None;

        assert_eq!(outcome.result, blocked("untrusted_result"), "{name}");
        assert_eq!(delivery.jobs(run, Role::Developer), 1, "{name}");
        assert!(delivery.agent_findings(run).await.is_empty(), "{name}");
        assert!(
            delivery.heads(run, Role::Developer).await.is_empty(),
            "{name}"
        );
        delivery.assert_nothing_to_claim(run).await;
    }
}

#[tokio::test]
async fn task_document_is_redacted() {
    const SECRET: &str = "sk-fixture-1a2b3c4d5e6f";
    let delivery = Delivery::new().await;
    delivery.world.registry.register("fixture", SECRET);
    let run = delivery
        .start_run_titled(&format!("Rotate {SECRET} in the client"))
        .await;

    for (node, role) in [("context", Role::Explorer), ("analysis", Role::Analyst)] {
        let claim = delivery.claim_step(run, node).await;
        assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
        let seen = delivery.cluster.seen(run.id, role);
        assert_eq!(seen.len(), 1, "{node}");
        let text = String::from_utf8(seen[0].inputs["task.json"].clone()).expect("UTF-8");
        assert!(!text.contains(SECRET), "{node}: {text}");
        let task: Value = serde_json::from_str(&text).expect("task.json");
        assert_eq!(task["task_id"], json!(run.task_id), "{node}");
        let title = task["task"]["title"].as_str().expect("a title");
        assert!(title.starts_with("Rotate "), "{node}: {title}");
    }
}

/// A developer Job whose transcript has this many lines.
fn transcript_of(lines: usize) -> Act {
    Act::uploads(move |uploads| {
        let transcript = uploads
            .iter_mut()
            .find(|upload| upload.name.starts_with("transcript-"))
            .expect("the transcript");
        transcript.bytes = "{}\n".repeat(lines).into_bytes();
    })
}

#[tokio::test]
async fn transcript_with_too_many_lines_is_refused() {
    let delivery = Delivery::new().await;

    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    delivery
        .cluster
        .script(Role::Developer, transcript_of(MAX_TRANSCRIPT_LINES));
    assert_eq!(delivery.step(&claim).await.result, StepResult::Succeeded);
    assert_eq!(delivery.jobs(run, Role::Developer), 1);

    let run = delivery.start_run().await;
    let claim = delivery.developer_claim(run).await;
    delivery
        .cluster
        .script(Role::Developer, transcript_of(MAX_TRANSCRIPT_LINES + 1));

    let outcome = delivery.step(&claim).await;

    assert_eq!(outcome.result, blocked("untrusted_result"));
    assert_eq!(delivery.jobs(run, Role::Developer), 1);
    assert!(delivery.heads(run, Role::Developer).await.is_empty());
    delivery.assert_nothing_to_claim(run).await;
}
