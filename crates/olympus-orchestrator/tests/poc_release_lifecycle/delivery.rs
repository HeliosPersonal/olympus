//! L2: the delivery to the waiting approval, over one restart of the orchestrator.

use std::collections::BTreeSet;

use olympus_domain::ids::RunId;
use uuid::Uuid;

use crate::{
    harness::REPOSITORY,
    world::{Slice, count},
};

/// Delivers to the waiting `approval` step, restarting while `ci` is deferred, and returns the
/// merged commit `S`.
pub async fn deliver_to_approval(slice: &Slice, run: RunId) -> String {
    let first = slice.orchestrator();
    slice
        .wait_for(
            "the ci_pending deferral of ci",
            run,
            "SELECT count(*) FROM olympus.execution_history h \
             JOIN olympus.step s ON s.id = h.step_id \
             WHERE h.run_id = $1 AND s.node_key = 'ci' \
             AND h.event_name = 'workflow.step.deferred' AND h.cause = 'ci_pending'",
            &first,
        )
        .await;
    first.stop().await;
    let second = slice.orchestrator();
    slice
        .wait_for(
            "the waiting approval",
            run,
            "SELECT count(*) FROM olympus.step \
             WHERE run_id = $1 AND node_key = 'approval' AND status = 'waiting'",
            &second,
        )
        .await;
    second.stop().await;
    assert_independent_roles(slice, run).await;
    assert_one_build_and_pair(slice, run).await
}

async fn attempts(slice: &Slice, run: RunId, role: &str) -> BTreeSet<Uuid> {
    sqlx::query_scalar("SELECT attempt_id FROM olympus.agent_job WHERE run_id = $1 AND role = $2")
        .bind(run.as_uuid())
        .bind(role)
        .fetch_all(&slice.db.admin)
        .await
        .expect("read the attempts")
        .into_iter()
        .collect()
}

/// `(branch, base_sha, newest head)` of the role branch.
async fn branch(slice: &Slice, run: RunId, role: &str) -> (String, String, String) {
    sqlx::query_as(
        "SELECT b.branch, b.base_sha, h.head_sha FROM olympus.role_branch b \
         JOIN olympus.role_branch_head h ON h.role_branch_id = b.id \
         WHERE b.run_id = $1 AND b.role = $2 ORDER BY h.seq DESC LIMIT 1",
    )
    .bind(run.as_uuid())
    .bind(role)
    .fetch_one(&slice.db.admin)
    .await
    .unwrap_or_else(|error| panic!("L2: the {role} branch: {error}"))
}

async fn assert_independent_roles(slice: &Slice, run: RunId) {
    let developer = attempts(slice, run, "developer").await;
    let qa = attempts(slice, run, "qa").await;
    assert!(
        !developer.is_empty() && !qa.is_empty() && developer.is_disjoint(&qa),
        "L2: separate Developer and QA attempts: {developer:?} {qa:?}"
    );
    let (developer_branch, developer_base, developer_head) = branch(slice, run, "developer").await;
    let (qa_branch, qa_base, qa_head) = branch(slice, run, "qa").await;
    assert_ne!(developer_branch, qa_branch, "L2: distinct role branches");
    assert_ne!(developer_head, qa_head, "L2: distinct head commits");
    assert_eq!(developer_base, qa_base, "L2: an equal base");
    let verdict: (String, String) = sqlx::query_as(
        "SELECT developer_sha, qa_sha FROM olympus.verification_verdict \
         WHERE run_id = $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(run.as_uuid())
    .fetch_one(&slice.db.admin)
    .await
    .expect("L2: a verdict");
    assert_eq!(
        verdict,
        (developer_head, qa_head),
        "L2: the verdict is about the two heads"
    );
}

async fn assert_one_build_and_pair(slice: &Slice, run: RunId) -> String {
    let merged: String =
        sqlx::query_scalar("SELECT merged_sha FROM olympus.candidate_merge WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&slice.db.admin)
            .await
            .expect("L2: the recorded merge");
    let main = slice.world.github().branch_tip(REPOSITORY, "main");
    assert_eq!(main.as_deref(), Some(merged.as_str()), "L2: main is S");
    let dispatches = slice.world.github().dispatches();
    let builds: Vec<_> = dispatches
        .iter()
        .filter(|dispatch| dispatch.git_ref == "main")
        .collect();
    let [build] = builds.as_slice() else {
        panic!("L2: one candidate build on main: {dispatches:?}");
    };
    assert_eq!(
        build.workflow, "candidate-build.yml",
        "L2: the build workflow"
    );
    assert_eq!(build.inputs["source_sha"], merged, "L2: the build is of S");
    let pairs = format!(
        "release_evidence e JOIN olympus.release_candidate c ON c.id = e.candidate_id \
         WHERE c.run_id = '{run}' AND e.kind = 'pair'"
    );
    assert_eq!(
        count(&slice.db.admin, &pairs).await,
        1,
        "L2: one pair record"
    );
    merged
}
