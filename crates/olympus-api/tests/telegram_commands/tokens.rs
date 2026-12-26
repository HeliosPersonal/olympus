//! The single-use action tokens.

use chrono::Duration;
use olympus_app::owner_channel::{ActionTokens, NewAction, TokenError};
use olympus_domain::{
    domain::status::RunStatus,
    ids::RunId,
    owner_channel::{BotActionKind, CommandReply, Locale, Target, render_command},
};
use olympus_postgres::owner_channel::PgActionTokens;
use olympus_testkit::{owner_channel::insert_observer, telegram::seed};
use tokio::task::JoinSet;

use crate::support::*;

/// A running run and the `Pause T-1` token of its `/runs` button.
async fn pause_button(world: &World) -> (seed::Run, String) {
    let run = world.run("T-1", "First", "running", None).await;
    let replies = world.send("/runs").await;
    let token = data(&replies, "Pause T-1");
    (run, token)
}

fn said(reply: &CommandReply) -> String {
    render_command(reply, Locale::En)
}

async fn pauses(world: &World) -> i64 {
    world
        .count("SELECT count(*) FROM olympus.execution_history WHERE event_name = 'workflow.run.paused'")
        .await
}

#[tokio::test]
async fn token_single_use() {
    let world = setup().await;
    let (run, token) = pause_button(&world).await;
    world.press(&token).await;
    let again = world.press(&token).await;
    assert_says(
        &again,
        &said(&CommandReply::AlreadyUsed {
            status: RunStatus::Blocked,
        }),
    );
    assert_eq!(pauses(&world).await, 1);
    assert_eq!(world.run_state(run.id).await.0, "blocked");
}

#[tokio::test]
async fn token_expired_at_ttl() {
    let world = setup().await;
    let (run, token) = pause_button(&world).await;
    world.clock.advance(Duration::seconds(86_400));
    let reply = world.press(&token).await;
    assert_says(
        &reply,
        &said(&CommandReply::Expired {
            status: RunStatus::Running,
        }),
    );
    assert_eq!(world.run_state(run.id).await.0, "running");
    assert_eq!(pauses(&world).await, 0);
}

#[tokio::test]
async fn token_stale_after_state_change() {
    let world = setup().await;
    let (run, token) = pause_button(&world).await;
    world
        .exec(&format!(
            "UPDATE olympus.run SET updated_at = updated_at + interval '1 second' WHERE id = '{}'",
            run.id
        ))
        .await;
    let reply = world.press(&token).await;
    assert_says(
        &reply,
        &said(&CommandReply::ChangedSince {
            status: RunStatus::Running,
        }),
    );
    assert_eq!(world.run_state(run.id).await.0, "running");
    assert_eq!(pauses(&world).await, 0);
}

fn action(world: &World, run: &seed::Run) -> NewAction {
    NewAction {
        member_id: world.owner,
        chat_id: USER,
        decision_key: format!("run:{}", run.id),
        action: BotActionKind::PauseRun,
        target: Target::Run(RunId(run.id)),
        ttl_secs: 86_400,
    }
}

#[tokio::test]
async fn token_other_member_is_unknown() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    let other = insert_observer(&world.db, "other-sub", &[]).await;
    let tokens = PgActionTokens::new(world.db.app.clone(), world.clock.clone());
    let token = within(tokens.issue(action(&world, &run)))
        .await
        .expect("issue");
    let refused = within(tokens.redeem(&token, 1, other)).await;
    assert!(matches!(refused, Err(TokenError::Unknown)));
    assert!(within(tokens.redeem(&token, 2, world.owner)).await.is_ok());
}

#[tokio::test]
async fn concurrent_redeem_has_one_winner() {
    let world = setup().await;
    let run = world.run("T-1", "First", "running", None).await;
    let tokens = std::sync::Arc::new(PgActionTokens::new(
        world.db.app.clone(),
        world.clock.clone(),
    ));
    let token = within(tokens.issue(action(&world, &run)))
        .await
        .expect("issue");
    let mut presses = JoinSet::new();
    for update in 1..=2 {
        let (tokens, token, owner) = (tokens.clone(), token.clone(), world.owner);
        presses.spawn(async move { tokens.redeem(&token, update, owner).await });
    }
    let results = within(presses.join_all()).await;
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(TokenError::Used { .. })))
            .count(),
        1
    );
}
