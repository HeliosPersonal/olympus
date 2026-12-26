//! A smoke that ran another digest blocks the approval, without the delivery slice.

use std::sync::Arc;

use chrono::{SecondsFormat, SubsecRound, TimeDelta, Utc};
use olympus_app::release::{NewEvidence, PairEvidence, ProducerIdentity, ReleaseEvidence};
use olympus_domain::{
    clock::Clock,
    domain::actor::Actor,
    release::{EvidenceKind, Reason, approval::ApprovalDenial},
};
use olympus_postgres::{release::PgReleaseEvidence, workflow::signals::SignalError};
use olympus_testkit::{
    ManualClock, TestDb,
    release::{
        advance_to_approval, approve_release, record_producer_evidence, release_project,
        release_source_sha, seed_passed_verdict, seed_release_target, start_release_run,
    },
};
use serde_json::json;
use uuid::Uuid;

use crate::world::{TARGET, count, d0, d1};

pub async fn refused() {
    let db = TestDb::fresh().await;
    let clock = Arc::new(ManualClock::new(Utc::now().trunc_subsecs(0)));
    let project = release_project(&db, &clock, "constant-learning").await;
    seed_release_target(&db, project).await;
    let run = start_release_run(&db, &clock, project, "REL-1").await;
    advance_to_approval(&db, &clock, run).await;
    for kind in [EvidenceKind::Build, EvidenceKind::Tests] {
        record_producer_evidence(&db.app, clock.clone(), project, run, kind, &d1(), 1).await;
    }
    let at = |seconds| {
        (clock.now() - TimeDelta::seconds(seconds)).to_rfc3339_opts(SecondsFormat::Secs, true)
    };
    let evidence = PgReleaseEvidence::new(db.app.clone(), clock.clone());
    // Everything says passed, but the image that ran is not the candidate.
    evidence
        .record_evidence(NewEvidence {
            project,
            run,
            target: TARGET.to_owned(),
            kind: EvidenceKind::Smoke,
            source_sha: release_source_sha(),
            image_digest: d1(),
            producer: ProducerIdentity {
                repository: "HeliosPersonal/constant-learning".to_owned(),
                workflow: "HeliosPersonal/constant-learning/.github/workflows/\
                           candidate-build.yml@refs/heads/main"
                    .to_owned(),
                git_ref: "refs/heads/main".to_owned(),
                run_id: "42".to_owned(),
                run_attempt: 1,
            },
            result: json!({"status":"passed","fixture_id":"smoke-0123456789",
                "image_digest_run":d0(),"health_status":200,"cleanup":"removed",
                "started_at":at(120),"finished_at":at(60)}),
            observed_at: clock.now(),
        })
        .await
        .expect("record the smoke");
    let tree = "e".repeat(40);
    let verdict_id =
        seed_passed_verdict(&db, project, run, &"c".repeat(40), &"d".repeat(40), &tree).await;
    evidence
        .record_pair_evidence(
            &Actor::Orchestrator("orchestrator-1".into()),
            PairEvidence {
                project,
                run,
                merged_sha: release_source_sha(),
                merged_tree_sha: tree,
                verdict_id,
            },
        )
        .await
        .expect("record the pair");

    let subject = json!({"target": TARGET, "image_digest": d1(),
        "source_sha": release_source_sha(), "verification_revision": Uuid::now_v7().to_string()});
    let refused = approve_release(&db.app, &clock, project, run, subject).await;
    let Err(SignalError::Denied(ApprovalDenial::NotQualified(reasons))) = refused else {
        panic!("a smoke of another digest never qualifies: {refused:?}");
    };
    assert_eq!(reasons, [Reason::SmokeFailed], "only the smoke blocks");
    for table in ["approval", "release_approval", "operation"] {
        assert_eq!(count(&db.admin, table).await, 0, "{table}");
    }
}
