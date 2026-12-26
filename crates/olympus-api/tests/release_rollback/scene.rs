//! A production release of digest `1` over the previous digest `2`, and what follows it.

use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use olympus_app::release::{
    approval::{ClaimRequest, ReleaseApproval, ReportOutcome},
    observe::{ObservationStatus, RawSample, ReleaseObservations, SampleKind},
};
use olympus_domain::{
    clock::Clock,
    domain::{actor::Actor, status::NodeKind},
    ids::{ProjectId, RunId},
};
use olympus_postgres::{
    release::{PgReleaseApproval, observe::PgReleaseObservations},
    storage::claims::{ClaimConfig, ClaimRef, claim_next},
    workflow::receipts::{StepReceipt, StepResult, commit_result},
};
use olympus_testkit::{
    new_id,
    owner_channel::TestSession,
    release::{
        advance_to_approval, approve_release, candidate_subject, claim_request, deploy_caller,
        release_digest, release_project, report_request, seed_qualified_candidate,
        seed_release_target, start_release_run,
    },
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::support::{World, setup};

pub const TARGET: &str = "constant-learning-production";
const NAMESPACE: &str = "apps-production";
const DEPLOYMENT: &str = "constant-learning";
const POD: &str = "constant-learning-7d9f-abc/app";

/// The regressed digest.
pub fn current() -> String {
    release_digest('1')
}

/// The digest live before the regressed one.
pub fn previous() -> String {
    release_digest('2')
}

/// The commit of the previous digest, as the owner states it.
pub fn previous_sha() -> String {
    "b".repeat(40)
}

/// What the core knows about the previous digest.
#[derive(Clone, Copy, PartialEq)]
pub enum Previous {
    /// It was deployed and observed healthy.
    ObservedHealthy,
    /// The target ran it, but Olympus never observed it.
    Unobserved,
    /// The target's live digest was unknown.
    Absent,
}

/// The owner's statement that the previous digest is compatible.
pub fn statement() -> Value {
    json!({"from_digest":current(),"to_digest":previous(),"to_source_sha":previous_sha(),
        "migrations_added":0,"infisical_compatible":true,"evidence":"restore drill 2026-12-20"})
}

pub struct Scene {
    pub world: World,
    pub project: ProjectId,
    /// The run of the regressed release.
    pub run: RunId,
    pub observations: PgReleaseObservations,
}

/// A confirmed release of [`current`] whose observation window is open.
pub async fn scene(known: Previous) -> Scene {
    let world = setup().await;
    let project = release_project(&world.db, &world.clock, "constant-learning").await;
    seed_release_target(&world.db, project).await;
    let observations = PgReleaseObservations::new(world.db.app.clone(), world.clock.clone());
    let mut scene = Scene {
        world,
        project,
        run: RunId(Uuid::nil()),
        observations,
    };
    match known {
        Previous::ObservedHealthy => {
            let earlier = scene.deploy("REL-0", &previous()).await;
            scene.close_healthy(earlier, &previous()).await;
        }
        Previous::Unobserved => scene.set_live_digest(&previous()).await,
        Previous::Absent => {}
    }
    scene.run = scene.deploy("REL-1", &current()).await;
    scene
}

fn sample(
    kind: SampleKind,
    observed_at: DateTime<Utc>,
    value: f64,
    digest: Option<&str>,
) -> RawSample {
    RawSample {
        kind,
        observed_at,
        value,
        namespace: NAMESPACE.into(),
        deployment: DEPLOYMENT.into(),
        series: if kind == SampleKind::Restarts {
            POD.into()
        } else {
            String::new()
        },
        image_digest: digest.map(str::to_owned),
    }
}

impl Scene {
    pub fn now(&self) -> DateTime<Utc> {
        self.world.clock.now()
    }

    pub async fn set_live_digest(&self, digest: &str) {
        self.world
            .exec(&format!(
                "UPDATE olympus.release_target SET base_digest = '{digest}'"
            ))
            .await;
    }

    /// Runs one release to a confirmed rollout and completes its remaining steps.
    pub async fn deploy(&self, key: &str, digest: &str) -> RunId {
        let (db, clock) = (&self.world.db, &self.world.clock);
        let run = start_release_run(db, clock, self.project, key).await;
        advance_to_approval(db, clock, run).await;
        seed_qualified_candidate(&db.app, &db.admin, clock.clone(), self.project, run, digest)
            .await;
        let subject = candidate_subject(&db.app, clock.clone(), self.project, run).await;
        approve_release(&db.app, clock, self.project, run, subject.clone())
            .await
            .expect("approve the release");
        let (approval, live): (Uuid, Option<String>) = sqlx::query_as(
            "SELECT approval_id, target_revision FROM olympus.release_approval WHERE run_id = $1",
        )
        .bind(run.as_uuid())
        .fetch_one(&db.admin)
        .await
        .expect("the release approval");
        let port = PgReleaseApproval::new(db.app.clone(), clock.clone());
        let request = ClaimRequest {
            live_digest: live,
            ..claim_request(approval, &subject, "700")
        };
        let claimed = port
            .claim(&deploy_caller(self.project), request)
            .await
            .expect("claim the deploy");
        let report = report_request(&claimed.operation_key, "700", digest, self.now());
        let outcome = port
            .report(&deploy_caller(self.project), report)
            .await
            .expect("report the deploy");
        assert_eq!(outcome, ReportOutcome::Confirmed);
        self.drain().await;
        run
    }

    /// Completes every ready step, so that the next claim belongs to the next run.
    async fn drain(&self) {
        let (db, clock) = (&self.world.db, &self.world.clock);
        for _ in 0..10 {
            let claim = claim_next(&db.app, clock.as_ref(), "drain", &ClaimConfig::default())
                .await
                .expect("claim");
            let Some(claim) = claim else { return };
            let result = if claim.node_kind == NodeKind::Gate {
                StepResult::GatePassed
            } else {
                StepResult::Succeeded
            };
            let receipt = StepReceipt {
                claim: ClaimRef {
                    step_id: claim.step_id,
                    fencing_token: claim.fencing_token,
                },
                result,
                artifacts: Vec::new(),
                detail: json!({}),
            };
            commit_result(&db.app, clock.as_ref(), &Actor::System, receipt)
                .await
                .expect("commit");
        }
        panic!("the run never ran out of ready steps");
    }

    async fn observation_of(&self, run: RunId) -> Uuid {
        sqlx::query_scalar("SELECT id FROM olympus.release_observation WHERE run_id = $1")
            .bind(run.as_uuid())
            .fetch_one(&self.world.db.admin)
            .await
            .expect("one observation of the run")
    }

    async fn ingest(&self, id: Uuid, samples: Vec<RawSample>) {
        self.observations
            .ingest(id, samples)
            .await
            .expect("ingest the samples");
    }

    pub async fn close_healthy(&self, run: RunId, digest: &str) {
        let id = self.observation_of(run).await;
        let ends = self.now() + Duration::seconds(1800);
        let mut samples = Vec::new();
        for seconds in [30, 60, 90] {
            let at = ends - Duration::seconds(seconds);
            samples.push(sample(SampleKind::Generation, at, 7.0, None));
            samples.push(sample(SampleKind::Restarts, at, 0.0, Some(digest)));
        }
        for k in 1..=10 {
            let at = ends - Duration::seconds(k * 10);
            samples.push(sample(SampleKind::ErrorRatio, at, 0.0, None));
        }
        self.ingest(id, samples).await;
        self.world.clock.set(ends);
        self.expect_status(id, false, ObservationStatus::Healthy)
            .await;
    }

    /// Two restarts of the released image: a confirmed regression.
    pub async fn close_finding(&self) {
        let id = self.observation_of(self.run).await;
        let start = self.now();
        let digest = current();
        let at = |seconds| start + Duration::seconds(seconds);
        let samples = vec![
            sample(SampleKind::Restarts, at(60), 0.0, Some(&digest)),
            sample(SampleKind::Restarts, at(120), 2.0, Some(&digest)),
        ];
        self.ingest(id, samples).await;
        self.world.clock.set(at(200));
        self.expect_status(id, false, ObservationStatus::Finding)
            .await;
    }

    /// The signal source failed for the whole window.
    pub async fn close_unknown(&self) {
        let id = self.observation_of(self.run).await;
        self.world.clock.set(self.now() + Duration::seconds(1800));
        self.expect_status(id, true, ObservationStatus::Unknown)
            .await;
    }

    async fn expect_status(&self, id: Uuid, failed: bool, expected: ObservationStatus) {
        let status = self
            .observations
            .evaluate(id, failed)
            .await
            .expect("evaluate");
        assert_eq!(status, expected);
    }

    pub async fn prepare(&self) -> u32 {
        self.observations
            .prepare_rollbacks()
            .await
            .expect("prepare the rollbacks")
    }

    /// A session of a new member, signed in at the present instant of the test clock.
    pub async fn session(&self, role: &str) -> TestSession {
        let db = &self.world.db;
        let member = if role == "owner" {
            self.world.owner.as_uuid()
        } else {
            let member = new_id();
            sqlx::query("INSERT INTO olympus.member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::olympus.member_role)")
                .bind(member)
                .bind(member.to_string())
                .bind(role)
                .execute(&db.admin)
                .await
                .expect("member");
            sqlx::query(
                "INSERT INTO olympus.project_grant (member_id, project_id) VALUES ($1, $2)",
            )
            .bind(member)
            .bind(self.project.as_uuid())
            .execute(&db.admin)
            .await
            .expect("grant");
            member
        };
        let token = new_id().simple().to_string();
        let csrf_token = new_id().simple().to_string();
        sqlx::query("INSERT INTO olympus.session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, $4, $5, $6)")
            .bind(new_id())
            .bind(token.as_bytes())
            .bind(member)
            .bind(&csrf_token)
            .bind(self.now())
            .bind(self.now() + Duration::days(1))
            .execute(&db.admin)
            .await
            .expect("session");
        TestSession {
            cookie: format!("olympus_session={token}"),
            csrf_token,
        }
    }

    pub async fn get(&self, uri: &str) -> (StatusCode, Value) {
        let owner = self.session("owner").await;
        self.world.portal(&owner, "GET", uri, None).await
    }

    pub async fn post(
        &self,
        session: &TestSession,
        uri: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        self.world
            .portal(session, "POST", uri, Some(body.clone()))
            .await
    }

    pub fn statement_uri(&self, target: &str) -> String {
        format!(
            "/api/v1/projects/{}/release-targets/{target}/rollback-statements",
            self.project
        )
    }

    /// The owner records a statement; it must be accepted as new.
    pub async fn record(&self, body: &Value) -> Uuid {
        let owner = self.session("owner").await;
        let (status, value) = self.post(&owner, &self.statement_uri(TARGET), body).await;
        assert_eq!(status, StatusCode::CREATED, "{value}");
        value["id"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .unwrap_or_else(|| panic!("no statement id in {value}"))
    }

    /// The `rollback` field of the read route of a run.
    pub async fn rollback(&self, run: RunId) -> Value {
        let uri = format!("/api/v1/projects/{}/runs/{run}/rollback", self.project);
        let (status, value) = self.get(&uri).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        value["rollback"].clone()
    }

    pub async fn rollback_runs(&self) -> Vec<Uuid> {
        sqlx::query_scalar("SELECT run_id FROM olympus.release_rollback")
            .fetch_all(&self.world.db.admin)
            .await
            .expect("the rollback rows")
    }

    pub async fn count(&self, table: &str) -> i64 {
        self.world
            .count(&format!("SELECT count(*) FROM olympus.{table}"))
            .await
    }

    pub async fn count_of(&self, table: &str, run: RunId) -> i64 {
        self.world
            .count(&format!(
                "SELECT count(*) FROM olympus.{table} WHERE run_id = '{run}'"
            ))
            .await
    }
}

/// A finding with a compatible statement, and the prepared rollback run. Its `approval` step is
/// driven until it waits. Returns the scene, the rollback run and the statement id.
pub async fn proposed() -> (Scene, RunId, Uuid) {
    let scene = scene(Previous::Unobserved).await;
    scene.close_finding().await;
    let statement = scene.record(&statement()).await;
    assert_eq!(scene.prepare().await, 1);
    let runs = scene.rollback_runs().await;
    let [run] = runs.as_slice() else {
        panic!("one rollback run: {runs:?}");
    };
    let run = RunId(*run);
    advance_to_approval(&scene.world.db, &scene.world.clock, run).await;
    (scene, run, statement)
}
