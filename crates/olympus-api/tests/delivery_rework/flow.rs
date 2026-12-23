//! What the routing and CI cases drive and read: oracle answers, gate decisions, the step table,
//! the provider calls and the CI step.

use std::{io::Write, time::Duration};

use olympus_app::{delivery::StepOutcome, execution::Claim, tasks::TaskBoard};
use olympus_domain::{
    ids::{RunId, TaskId},
    workflow::{failure::FailureClass, roles::Role, step_result::StepResult},
};
use olympus_postgres::PgTaskBoard;
use olympus_testkit::github::{Dispatch, Endpoint};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use crate::{
    cluster::{Act, finding},
    support::{DEVELOPER_PATH, Delivery, REPO, Run, actor, commit_file},
};

pub const GREEN: [(&str, Option<&str>); 1] = [("completed", Some("success"))];
pub const RED: [(&str, Option<&str>); 1] = [("completed", Some("failure"))];

pub fn transient(result: &StepResult) -> bool {
    matches!(
        result,
        StepResult::Failed {
            class: FailureClass::Transient,
            ..
        }
    )
}

pub fn gate_failed(reason: &str) -> StepResult {
    StepResult::GateFailed {
        reason: reason.to_owned(),
    }
}

/// A finding with this responsible role, or with none.
pub fn blamed(kind: &str, severity: &str, responsible: Option<&str>) -> Value {
    let mut found = finding(kind, severity, "What was found.", json!({}));
    match responsible {
        Some(role) => found["responsible"] = json!(role),
        None => {
            found
                .as_object_mut()
                .expect("a finding")
                .remove("responsible");
        }
    }
    found
}

/// An Oracle that reports these findings and, with `approved`, reviews the QA correction.
pub fn oracle(findings: Vec<Value>, approved: Option<bool>) -> Act {
    Act::work(move |work| {
        work.result["findings"] = Value::Array(findings);
        if let Some(approved) = approved {
            work.result["data"] = json!({"qa_correction_review": {
                "approved": approved,
                "rationale": "The check expected the wrong answer."
            }});
        }
    })
}

/// A role that reports one finding beside its work.
pub fn reports(found: Value) -> Act {
    Act::work(move |work| work.result["findings"] = json!([found]))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub node: String,
    pub iteration: i32,
    pub route: String,
    pub category: Option<String>,
    pub reason: String,
    pub verdict_id: Option<Uuid>,
    pub review_id: Option<Uuid>,
}

impl Decision {
    pub fn summary(&self) -> (&str, &str, Option<&str>, &str) {
        (
            &self.node,
            &self.route,
            self.category.as_deref(),
            &self.reason,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub id: Uuid,
    pub developer_sha: String,
    pub qa_sha: String,
    pub composed: String,
    pub outcome: String,
}

impl Delivery {
    pub fn board(&self) -> PgTaskBoard {
        PgTaskBoard::new(self.world.db.app.clone(), self.world.clock.clone())
    }

    /// Runs a failed or rejected step again, as the owner does.
    pub async fn rerun(&self, run: Run, node: &str) {
        self.board()
            .rerun(self.project(), run.id, node, &actor())
            .await
            .expect("rerun");
    }

    /// Completes the steps before `node`, runs it and commits.
    pub async fn run_to(&self, run: Run, node: &str) -> (Claim, StepOutcome) {
        let claim = self.claim_step(run, node).await;
        let outcome = self.step_as_dispatched(&claim).await;
        (claim, outcome)
    }

    /// `(node, iteration, status)` of every step of the run.
    pub async fn steps(&self, run: Run) -> Vec<(String, i32, String)> {
        sqlx::query_as(
            "SELECT node_key, iteration, status::text FROM olympus.step WHERE run_id = $1 \
             ORDER BY iteration, node_key",
        )
        .bind(run.id.as_uuid())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read the steps")
    }

    /// The nodes that have a step of this iteration, sorted.
    pub async fn nodes_of(&self, run: Run, iteration: i32) -> Vec<String> {
        let mut nodes: Vec<String> = self
            .steps(run)
            .await
            .into_iter()
            .filter(|step| step.1 == iteration)
            .map(|step| step.0)
            .collect();
        nodes.sort();
        nodes
    }

    pub async fn last_iteration(&self, run: Run) -> i32 {
        let steps = self.steps(run).await;
        steps.iter().map(|step| step.1).max().expect("a step")
    }

    pub async fn decisions(&self, run: Run) -> Vec<Decision> {
        sqlx::query(
            "SELECT d.node_key, s.iteration, d.route, d.category, d.reason, d.verdict_id, \
             d.review_id FROM olympus.rework_decision d \
             JOIN olympus.step s ON s.id = d.gate_step_id WHERE d.run_id = $1 \
             ORDER BY s.iteration, \
             array_position(ARRAY['gate_implementation', 'gate_tests', 'ci_gate'], d.node_key)",
        )
        .bind(run.id.as_uuid())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read the decisions")
        .iter()
        .map(|row| Decision {
            node: row.get("node_key"),
            iteration: row.get("iteration"),
            route: row.get("route"),
            category: row.get("category"),
            reason: row.get("reason"),
            verdict_id: row.get("verdict_id"),
            review_id: row.get("review_id"),
        })
        .collect()
    }

    /// The step table and the decisions, for the evidence of the pull request.
    pub async fn print_evidence(&self, run: Run, case: &str) {
        let mut out = std::io::stderr().lock();
        let steps = self.steps(run).await;
        let decisions = self.decisions(run).await;
        writeln!(out, "{case}: steps {steps:?}").expect("write");
        writeln!(out, "{case}: rework_decision {decisions:?}").expect("write");
    }

    /// The verdicts of the run, oldest first.
    pub async fn verdicts(&self, run: Run) -> Vec<Verdict> {
        sqlx::query(
            "SELECT id, developer_sha, qa_sha, composed_commit_sha, outcome \
             FROM olympus.verification_verdict WHERE run_id = $1 ORDER BY seq",
        )
        .bind(run.id.as_uuid())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read the verdicts")
        .iter()
        .map(|row| Verdict {
            id: row.get("id"),
            developer_sha: row.get("developer_sha"),
            qa_sha: row.get("qa_sha"),
            composed: row.get("composed_commit_sha"),
            outcome: row.get("outcome"),
        })
        .collect()
    }

    pub async fn verdict(&self, run: Run) -> Verdict {
        self.verdicts(run).await.pop().expect("a verdict")
    }

    pub async fn count_kind(&self, run: Run, kind: &str) -> usize {
        let findings = self.findings(run).await;
        findings.iter().filter(|found| found.kind == kind).count()
    }

    /// The `findings.json` of the newest Job of the role, when it has one.
    pub fn findings_input(&self, run: Run, role: Role) -> Option<Value> {
        let seen = self.cluster.seen(run.id, role);
        let job = seen.last().expect("a Job of the role");
        job.inputs
            .get("findings.json")
            .map(|bytes| serde_json::from_slice(bytes).expect("findings.json"))
    }

    /// Moves the developer head after whatever was verified before.
    pub async fn move_developer_head(&self, run: Run) {
        let worktree = self.worktree(run, Role::Developer).await;
        commit_file(&worktree.path, DEVELOPER_PATH, "pub fn later() {}\n");
        self.record_head(&worktree).await;
    }

    /// The workflow runs that were dispatched for the run, oldest first.
    pub fn dispatches(&self, run: Run) -> Vec<Dispatch> {
        let id = run.id.to_string();
        self.world
            .github
            .dispatches()
            .into_iter()
            .filter(|sent| sent.inputs.get("olympus_run_id") == Some(&id))
            .collect()
    }

    /// The pushes that GitHub accepted, of every run.
    pub fn pushes(&self) -> usize {
        self.world
            .github
            .calls()
            .iter()
            .filter(|call| call.endpoint == Endpoint::Push && call.status == 200)
            .count()
    }

    pub fn pull_requests(&self) -> Vec<Value> {
        self.world.github.pull_requests(REPO)
    }

    /// `(operation, state)` of the tool calls of the run, oldest first.
    pub async fn tool_calls(&self, run: Run) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT operation, state FROM olympus.tool_call WHERE run_id = $1 \
             ORDER BY created_at, id",
        )
        .bind(run.id.as_uuid())
        .fetch_all(&self.world.db.admin)
        .await
        .expect("read the calls")
    }

    pub async fn grant_roles(&self, run: Run) -> Vec<String> {
        sqlx::query_scalar("SELECT DISTINCT role FROM olympus.tool_grant WHERE run_id = $1")
            .bind(run.id.as_uuid())
            .fetch_all(&self.world.db.admin)
            .await
            .expect("read the grants")
    }

    pub async fn integration_branch(&self, run: Run) -> String {
        let key: String = sqlx::query_scalar("SELECT task_key FROM olympus.task WHERE id = $1")
            .bind(run.task_id.as_uuid())
            .fetch_one(&self.world.db.admin)
            .await
            .expect("read the task");
        olympus_domain::workflow::role_branch::integration_branch_name(&key, run.id)
            .expect("a branch name")
    }

    /// Ends the newest dispatched run of the run with `conclusion` and sets the check runs of
    /// its head.
    pub fn conclude(&self, run: Run, conclusion: &str, checks: &[(&str, Option<&str>)]) {
        let sent = self.dispatches(run).pop().expect("a dispatched run");
        self.world
            .github
            .complete_run(REPO, sent.run_id, conclusion);
        self.world
            .github
            .set_check_runs(REPO, &sent.head_sha, checks);
    }

    /// The next claim of the run, which has to be `ci`, handled once.
    pub async fn look(&self, run: Run) -> (Claim, StepOutcome) {
        let claim = self.claim(run).await;
        assert_eq!(claim.node_key, "ci");
        let outcome = self.step_as_dispatched(&claim).await;
        (claim, outcome)
    }

    /// Takes a claimed `ci` step through a green run and green checks.
    pub async fn pass_ci(&self, claim: &Claim) {
        let run = run_of(claim.run_id);
        let outcome = self.step_as_dispatched(claim).await;
        assert!(transient(&outcome.result), "{:?}", outcome.result);
        self.conclude(run, "success", &GREEN);
        let (_, outcome) = self.look(run).await;
        assert_eq!(outcome.result, StepResult::Succeeded);
    }

    /// Lets the handler look `times` times at the call it waits for, without ending.
    pub async fn polls<T>(&self, work: &mut (impl Future<Output = T> + Unpin), times: usize) {
        for _ in 0..times {
            tokio::select! {
                _ = &mut *work => panic!("the step ended while it had to wait"),
                () = self.faults.call_read.notified() => {}
                () = tokio::time::sleep(Duration::from_secs(60)) => {
                    panic!("the step does not look at its call");
                }
            }
        }
    }
}

/// The run of a claim, for the reads that use its id only.
fn run_of(id: RunId) -> Run {
    Run {
        id,
        task_id: TaskId(Uuid::nil()),
    }
}
