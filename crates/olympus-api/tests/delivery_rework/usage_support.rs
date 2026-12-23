//! What the usage cases of the delivery script and read.

use chrono::TimeDelta;
use olympus_app::{execution::Claim, profiles::RoleProfiles};
use olympus_domain::{
    profiles::{NewProfile, ProfileBudget},
    workflow::roles::Role,
};
use olympus_postgres::profiles::PgRoleProfiles;
use uuid::Uuid;

use crate::{
    cluster::{Act, End, TRANSCRIPT_MEDIA},
    support::{Delivery, Run, actor},
};

#[derive(Debug, PartialEq, sqlx::FromRow)]
pub struct UsageRow {
    pub role: Option<String>,
    pub billing_mode: String,
    pub complete: bool,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cache_read_tokens: Option<i64>,
    pub cache_write_tokens: Option<i64>,
}

pub async fn usage_rows(delivery: &Delivery, run: Run) -> Vec<UsageRow> {
    sqlx::query_as(
        "SELECT role,billing_mode,complete,input_tokens,output_tokens,cache_read_tokens,\
         cache_write_tokens FROM olympus.attempt_usage WHERE run_id=$1 \
         ORDER BY recorded_at,attempt_id",
    )
    .bind(run.id.as_uuid())
    .fetch_all(&delivery.world.db.admin)
    .await
    .expect("read the usage")
}

pub async fn exhaustions(delivery: &Delivery, run: Run) -> Vec<Option<String>> {
    sqlx::query_scalar("SELECT exhaustion FROM olympus.job_charge WHERE run_id=$1")
        .bind(run.id.as_uuid())
        .fetch_all(&delivery.world.db.admin)
        .await
        .expect("read the charges")
}

pub async fn exhausted_events(delivery: &Delivery) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM olympus.audit_event WHERE event_name='usage.budget.exhausted'",
    )
    .fetch_one(&delivery.world.db.admin)
    .await
    .expect("count the events")
}

/// The next revision of the profile of `role`, with this token limit for a run.
pub async fn limit_run_tokens(delivery: &Delivery, role: Role, max_run_tokens: u64) {
    let profiles = PgRoleProfiles::new(delivery.world.db.app.clone(), delivery.world.clock.clone());
    let latest = profiles
        .latest(delivery.project(), role.as_str())
        .await
        .unwrap_or_else(|_| panic!("read the profile"))
        .expect("a published profile")
        .profile;
    let limited = NewProfile {
        budget: ProfileBudget {
            max_run_tokens: Some(max_run_tokens),
            ..latest.budget
        },
        ..latest
    };
    profiles
        .publish(&actor(), limited)
        .await
        .unwrap_or_else(|_| panic!("publish the profile"));
}

/// The Job reports the usage of this transcript instead of the standard one.
pub fn reporting(transcript: Vec<u8>) -> Act {
    Act::uploads(move |uploads| {
        let upload = uploads
            .iter_mut()
            .find(|upload| upload.media_type == TRANSCRIPT_MEDIA)
            .expect("a transcript");
        upload.bytes = transcript;
    })
}

pub fn success_fixture() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/agent-clients/claude/success.jsonl"
    ))
    .expect("read the fixture")
}

/// A new run and the claim of its first step.
pub async fn context(delivery: &Delivery, run: Run) -> Claim {
    let claim = delivery.claim(run).await;
    assert_eq!(claim.node_key, "context");
    claim
}

pub fn exit(code: i32, message: Option<String>) -> Act {
    Act::ending(End::Exit { code, message })
}

pub fn fails_without_transcript() -> Act {
    Act::uploads(|uploads| uploads.retain(|upload| upload.media_type != TRANSCRIPT_MEDIA)).and_end(
        End::Exit {
            code: 1,
            message: None,
        },
    )
}

/// Makes the run `age` seconds old, with one quota park over all of that time.
pub async fn age_parked_run(delivery: &Delivery, claim: &Claim, age: i64) {
    let now = delivery.world.now();
    let created = now - TimeDelta::seconds(age);
    sqlx::query("UPDATE olympus.run SET created_at=$2 WHERE id=$1")
        .bind(claim.run_id.as_uuid())
        .bind(created)
        .execute(&delivery.world.db.admin)
        .await
        .expect("age the run");
    sqlx::query(
        "INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,state,fired_at,\
         created_at) VALUES ($1,$2,$3,$4,'retry',$5,'fired',$5,$6)",
    )
    .bind(Uuid::now_v7())
    .bind(claim.project_id.as_uuid())
    .bind(claim.run_id.as_uuid())
    .bind(claim.step_id.as_uuid())
    .bind(now)
    .bind(created)
    .execute(&delivery.world.db.admin)
    .await
    .expect("insert the park");
}
