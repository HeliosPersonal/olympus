//! What the `merge` and `candidate` steps need beside the delivery world: the release target,
//! the ports of both steps, the build evidence that the producer records and the drivers that take
//! both steps to success.

use std::sync::Arc;

use olympus_app::{
    delivery::candidate::CandidatePorts,
    execution::Claim,
    release::{NewEvidence, ProducerIdentity, ReleaseEvidence},
};
use olympus_domain::{release::EvidenceKind, workflow::step_result::StepResult};
use olympus_integrations::github::{GithubApp, HttpGithub, TokenMinter};
use olympus_postgres::{delivery::PgDeliveryLedger, release::PgReleaseEvidence};
use olympus_testkit::github::{Dispatch, app_keys};
use serde_json::json;
use uuid::Uuid;

use crate::{
    flow::transient,
    support::{Delivery, REPO, Run},
};

pub const TARGET: &str = "widgets-production";
const IMAGE: &str = "ghcr.io/acme/widgets";
pub const BUILD_WORKFLOW: &str =
    "acme/widgets/.github/workflows/candidate-build.yml@refs/heads/main";

impl Delivery {
    /// The release target whose build workflow the `candidate` step dispatches.
    pub async fn seed_release_target(&self) {
        sqlx::query(
            "INSERT INTO olympus.release_target (id, project_id, target_id, namespace, \
             deployment, image_repo, public_host, source_repository, source_workflow, \
             deploy_repository, deploy_workflow, created_at, updated_at) \
             VALUES ($1, $2, $3, 'apps-production', 'widgets', $4, 'widgets.example.org', $5, \
             $6, 'acme/infrastructure', '.github/workflows/olympus-deploy.yml', $7, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(self.project().as_uuid())
        .bind(TARGET)
        .bind(IMAGE)
        .bind(REPO)
        .bind(BUILD_WORKFLOW)
        .bind(self.world.now())
        .execute(&self.world.db.admin)
        .await
        .expect("insert the release target");
    }

    pub fn evidence(&self) -> PgReleaseEvidence {
        PgReleaseEvidence::new(self.world.db.app.clone(), self.world.clock.clone())
    }

    pub fn candidate_ports(&self) -> CandidatePorts {
        let app = GithubApp {
            app_id: 12_345,
            installation_id: 678,
            repositories: vec![REPO.to_owned()],
        };
        let minter = TokenMinter::new(app, &app_keys()[0].private_pem, self.world.clock.clone())
            .expect("a valid app key");
        CandidatePorts {
            ledger: Arc::new(PgDeliveryLedger::new(
                self.world.db.app.clone(),
                self.world.clock.clone(),
            )),
            github: Arc::new(
                HttpGithub::new(self.world.endpoints(), minter).expect("a GitHub client"),
            ),
            evidence: Arc::new(self.evidence()),
        }
    }

    /// The command that does this is a later card.
    pub async fn enable_auto_merge(&self) {
        sqlx::query("UPDATE olympus.project_repository SET auto_merge = true")
            .execute(&self.world.db.admin)
            .await
            .expect("enable automatic merge");
    }

    /// The build evidence of the commit, as the candidate build workflow records it.
    pub async fn record_build(&self, run: Run, source_sha: &str) {
        let evidence = NewEvidence {
            project: self.project(),
            run: run.id,
            target: TARGET.to_owned(),
            kind: EvidenceKind::Build,
            source_sha: source_sha.to_owned(),
            image_digest: format!("sha256:{}", "1".repeat(64)),
            producer: ProducerIdentity {
                repository: REPO.to_owned(),
                workflow: BUILD_WORKFLOW.to_owned(),
                git_ref: "refs/heads/main".to_owned(),
                run_id: "42".to_owned(),
                run_attempt: 1,
            },
            result: json!({"image": IMAGE}),
            observed_at: self.world.now(),
        };
        self.evidence()
            .record_evidence(evidence)
            .await
            .expect("record the build evidence");
    }

    /// The dispatched runs of the run on `main`.
    pub fn builds(&self, run: Run) -> Vec<Dispatch> {
        let mut sent = self.dispatches(run);
        sent.retain(|sent| sent.git_ref == "main");
        sent
    }

    /// Takes a claimed `merge` step of a run with green checks through an automatic merge.
    pub async fn pass_merge(&self, claim: &Claim) {
        self.enable_auto_merge().await;
        let outcome = self.step_as_dispatched(claim).await;
        assert_eq!(outcome.result, StepResult::Succeeded);
    }

    /// Takes a claimed `candidate` step through the dispatch and the recorded build.
    pub async fn pass_candidate(&self, claim: &Claim) {
        let outcome = self.step_as_dispatched(claim).await;
        assert!(transient(&outcome.result), "{:?}", outcome.result);
        let run = Run {
            id: claim.run_id,
            task_id: olympus_domain::ids::TaskId(Uuid::nil()),
        };
        let merged =
            self.builds(run).pop().expect("a dispatched build").inputs["source_sha"].clone();
        self.record_build(run, &merged).await;
        let claim = self.claim(run).await;
        assert_eq!(claim.node_key, "candidate");
        let outcome = self.step_as_dispatched(&claim).await;
        assert_eq!(outcome.result, StepResult::Succeeded);
    }
}
