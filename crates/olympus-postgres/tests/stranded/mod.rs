//! One run on a graph of its own, driven through the ports on a manual clock.

// reason: test code may read the wall clock; each test binary uses its own part of the fixture
#![allow(clippy::disallowed_methods, dead_code)]

use std::{collections::HashMap, sync::Arc};

use chrono::{DateTime, Duration, Utc};
use olympus_app::{
    capacity::{CapacityControl, Instance, InstanceRegistry},
    execution::{Claim, StepEngine, WorkQueue},
};
use olympus_domain::{
    domain::{actor::Actor, status::NodeKind},
    ids::{MemberId, ProjectId, RunId},
    storage::claims::{ClaimConfig, ClaimRef},
    workflow::{
        graph::WorkflowGraph,
        semantics::SemanticsPolicy,
        step_result::{StepReceipt, StepResult},
    },
};
use olympus_postgres::{
    PgCapacity, PgExecution,
    workflow::{
        retry::resume_parked_run,
        revisions::publish_revision,
        signals::{NewSignal, SignalKind, record_signal},
        start_run::{RequestKey, StartRunCommand, start_run_with_policy},
    },
};
use olympus_testkit::{ManualClock, TestDb, fixtures, new_id};
use serde_json::{Value, json};

pub type Node = (&'static str, &'static str, Value);

pub struct World {
    pub db: TestDb,
    pub clock: Arc<ManualClock>,
    pub engine: PgExecution,
    capacity: PgCapacity,
    project: ProjectId,
    pub run: RunId,
}

pub fn owner() -> Actor {
    Actor::Owner(MemberId(new_id()))
}

impl World {
    /// One running run of a graph with `nodes` joined by `edges`.
    pub async fn start(nodes: &[Node], edges: &[(&str, &str)]) -> Self {
        Self::start_with_rework(nodes, edges, &[]).await
    }

    /// Like [`World::start`], with rework edges `(gate, target, max_iterations)`.
    pub async fn start_with_rework(
        nodes: &[Node],
        edges: &[(&str, &str)],
        rework: &[(&str, &str, u32)],
    ) -> Self {
        let db = TestDb::fresh().await;
        let now = DateTime::from_timestamp_micros(Utc::now().timestamp_micros())
            .expect("current time fits PostgreSQL precision");
        let clock = Arc::new(ManualClock::new(now));
        let project = fixtures::insert_project(&db, "stranded").await;
        let task = fixtures::insert_task(&db, project, "T-1", "Task").await;
        let nodes: Vec<Value> = nodes
            .iter()
            .map(|(key, kind, config)| json!({"key":key,"kind":kind,"title":key,"role":null,"config":config}))
            .collect();
        let edges: Vec<Value> = edges
            .iter()
            .map(|(from, to)| json!({"from":from,"to":to,"kind":"next","max_iterations":null}))
            .chain(rework.iter().map(
                |(from, to, max)| json!({"from":from,"to":to,"kind":"rework","max_iterations":max}),
            ))
            .collect();
        let graph: WorkflowGraph =
            serde_json::from_value(json!({"schema_version":1,"nodes":nodes,"edges":edges}))
                .expect("the graph deserializes");
        publish_revision(
            &db.app,
            clock.as_ref(),
            project,
            "w",
            &graph,
            &Actor::System,
        )
        .await
        .expect("publish the graph");
        let command = StartRunCommand {
            project_id: project,
            request_key: RequestKey::try_from("stranded").expect("a request key"),
            task_id: task.id,
            expected_task_revision: 1,
            workflow_key: "w".into(),
            expected_workflow_revision: None,
            source_revision: "a".repeat(40),
            role_policy: serde_json::from_value(json!({"schema_version":1,"roles":{}}))
                .expect("parse the role policy"),
            budget: serde_json::from_value(json!({"schema_version":1,"max_wall_clock_ms":7200000,"max_attempts_per_step":3,"max_cost_usd_micros":null}))
                .expect("parse the budget"),
            route: serde_json::from_value(json!({"schema_version":1,"kind":"production_only","targets":["production"]}))
                .expect("parse the route"),
            actor: Actor::System,
        };
        let policy = SemanticsPolicy::release();
        let run = start_run_with_policy(&db.app, clock.as_ref(), command, &policy)
            .await
            .expect("start the run")
            .run
            .id;
        Self {
            engine: PgExecution::new(db.app.clone(), clock.clone()),
            capacity: PgCapacity::new(db.app.clone(), clock.clone()),
            db,
            clock,
            project,
            run,
        }
    }

    pub async fn claim(&self) -> Option<Claim> {
        self.engine
            .claim_next("worker", &ClaimConfig::default())
            .await
            .expect("claim")
    }

    pub async fn commit(&self, claim: &Claim, result: StepResult) {
        let receipt = StepReceipt {
            claim: ClaimRef {
                step_id: claim.step_id,
                fencing_token: claim.fencing_token,
            },
            result,
            artifacts: vec![],
            detail: json!({}),
        };
        self.engine
            .commit_result(&Actor::Orchestrator("worker".into()), receipt)
            .await
            .expect("commit");
    }

    /// Claims everything that is ready, keyed by node.
    pub async fn claim_all(&self) -> HashMap<String, Claim> {
        let mut claims = HashMap::new();
        while let Some(claim) = self.claim().await {
            claims.insert(claim.node_key.clone(), claim);
        }
        claims
    }

    /// Resumes a parked run as its owner does.
    pub async fn resume(&self) {
        resume_parked_run(&self.db.app, self.clock.as_ref(), self.run, &owner())
            .await
            .expect("resume the parked run");
    }

    /// Claims and finishes everything that is ready.
    pub async fn work(&self) {
        while let Some(claim) = self.claim().await {
            match claim.node_kind {
                NodeKind::Human | NodeKind::Wait => {
                    self.engine.begin_wait(&claim).await.expect("begin wait")
                }
                kind => {
                    if kind == NodeKind::Operation {
                        self.engine
                            .reserve_operation(&claim)
                            .await
                            .expect("reserve");
                    }
                    let result = if kind == NodeKind::Gate {
                        StepResult::GatePassed
                    } else {
                        StepResult::Succeeded
                    };
                    self.commit(&claim, result).await;
                }
            }
        }
    }

    /// Makes one instance with `supported` the only live one and applies the hold rule.
    pub async fn only_build(&self, supported: &[i32]) {
        self.clock.advance(Duration::seconds(61));
        let instance = Instance {
            worker_id: format!("build-{}", new_id().simple()),
            current_semantics: *supported.last().expect("a version"),
            supported_semantics: supported.to_vec(),
        };
        self.capacity.heartbeat(&instance).await.expect("register");
        self.capacity
            .hold_unsupported_runs(&Actor::System)
            .await
            .expect("apply the hold rule");
    }

    pub async fn decide(&self, decision: &str) {
        let signal = NewSignal {
            project_id: self.project,
            run_id: self.run,
            node_key: "approval".into(),
            iteration: None,
            correlation_id: "decision".into(),
            kind: SignalKind::Approval,
            source: owner(),
            payload: json!({"decision":decision}),
        };
        record_signal(&self.db.app, self.clock.as_ref(), signal)
            .await
            .expect("record the decision");
    }

    pub async fn run_state(&self) -> (String, Option<String>) {
        sqlx::query_as("SELECT status::text, status_reason FROM olympus.run WHERE id=$1")
            .bind(self.run.0)
            .fetch_one(&self.db.admin)
            .await
            .expect("read the run")
    }

    pub async fn step_state(&self, node: &str) -> String {
        sqlx::query_scalar("SELECT status::text FROM olympus.step WHERE run_id=$1 AND node_key=$2 ORDER BY iteration DESC LIMIT 1")
            .bind(self.run.0)
            .bind(node)
            .fetch_one(&self.db.admin)
            .await
            .expect("read the step")
    }

    pub async fn slots(&self) -> i64 {
        self.capacity.agent_cap().await.expect("agent cap").active
    }
}
