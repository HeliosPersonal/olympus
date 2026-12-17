//! Acceptance tests for the disposable-database harness (AC-01, T1).
//!
//! The pure cases exercise `database_url_from`. `connects_to_test_database`
//! is a real integration test: it never returns early and never uses
//! `#[ignore]`. It fails when `OLYMPUS_TEST_DATABASE_URL` is unset.

use olympus_core::testing::{HarnessError, database_url_from, require_database_url};

const MISSING_TEXT: &str = "OLYMPUS_TEST_DATABASE_URL is not set. Integration tests need a disposable PostgreSQL: run 'docker compose up -d postgres' and export OLYMPUS_TEST_DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55432/postgres.";

#[test]
fn missing_url_message_is_actionable() {
    let err = database_url_from(None).expect_err("an unset variable must be an error");
    assert_eq!(err, HarnessError::Missing);
    assert_eq!(err.to_string(), MISSING_TEXT);
    assert!(err.to_string().contains("docker compose up -d postgres"));
}

#[test]
fn empty_url_is_reported_as_empty() {
    let err = database_url_from(Some("")).expect_err("an empty variable must be an error");
    assert_eq!(err, HarnessError::Empty);
    assert_eq!(err.to_string(), MISSING_TEXT);
    assert!(err.to_string().contains("docker compose up -d postgres"));
}

#[test]
fn unparsable_url_is_reported() {
    let result = database_url_from(Some("not a url"));
    assert!(
        matches!(result, Err(HarnessError::Unparsable(_))),
        "expected Unparsable, got {result:?}"
    );
}

#[test]
fn non_local_host_is_refused() {
    for host in ["10.0.0.5", "db.example.com"] {
        let url = format!("postgres://postgres:postgres@{host}:5432/postgres");
        match database_url_from(Some(&url)) {
            Err(HarnessError::NonLocal { host: refused }) => assert_eq!(refused, host),
            other => panic!("host {host} must be refused, got {other:?}"),
        }
    }
    let message = database_url_from(Some("postgres://postgres:postgres@10.0.0.5:5432/postgres"))
        .expect_err("non-local host must be refused")
        .to_string();
    assert_eq!(
        message,
        "OLYMPUS_TEST_DATABASE_URL must point to a disposable local PostgreSQL (host 127.0.0.1, localhost or postgres); refusing '10.0.0.5'"
    );
}

#[test]
fn local_hosts_are_accepted() {
    for host in ["127.0.0.1", "localhost", "[::1]", "postgres"] {
        let url = format!("postgres://postgres:postgres@{host}:55432/postgres");
        let accepted = database_url_from(Some(&url))
            .unwrap_or_else(|e| panic!("host {host} must be accepted, got {e}"));
        assert_eq!(accepted, url);
    }
}

#[tokio::test]
async fn connects_to_test_database() {
    // Panics with MISSING_TEXT when the variable is unset. Never skipped.
    let url = require_database_url();
    let pool = sqlx::PgPool::connect(&url)
        .await
        .unwrap_or_else(|e| panic!("cannot connect to OLYMPUS_TEST_DATABASE_URL: {e}"));
    let one: i32 = sqlx::query_scalar("SELECT 1")
        .fetch_one(&pool)
        .await
        .expect("SELECT 1 must succeed");
    assert_eq!(one, 1);
    pool.close().await;
}
