//! Acceptance tests for the verified-backup gate (AC-13, T13).
//!
//! The gate reads `LATEST.json` from a temporary `OLYMPUS_BACKUP_ROOT`; it is never skipped.

mod common;

use common::{DEADLINE, Run, last_event, now, run_migrate, write_latest};

fn assert_gate_failed(run: &Run, reason: &str) {
    assert_eq!(
        run.status,
        Some(3),
        "a failed gate exits 3; stderr: {}",
        run.stderr
    );
    let event = last_event(&run.stdout);
    assert_eq!(event["event"], "backup_gate_failed", "{event}");
    assert_eq!(event["reason"], reason, "{event}");
}

fn check(root: &std::path::Path) -> Run {
    run_migrate(
        &["check-backup"],
        &[("OLYMPUS_BACKUP_ROOT", root.display().to_string())],
        &[],
        DEADLINE,
    )
}

#[test]
fn backup_gate_blocks() {
    // No LATEST.json at all.
    let none = tempfile::tempdir().expect("backup root");
    assert_gate_failed(&check(none.path()), "missing");

    // Written, but the restore was never verified.
    let unverified = tempfile::tempdir().expect("backup root");
    write_latest(
        unverified.path(),
        now() - chrono::Duration::hours(1),
        None,
        Some("abc123"),
    );
    assert_gate_failed(&check(unverified.path()), "unverified");

    // Verified, but the dump has no checksum.
    let no_checksum = tempfile::tempdir().expect("backup root");
    write_latest(
        no_checksum.path(),
        now() - chrono::Duration::hours(1),
        Some(now()),
        Some(""),
    );
    assert_gate_failed(&check(no_checksum.path()), "missing");

    // Verified, but 24 hours and 1 minute old.
    let stale = tempfile::tempdir().expect("backup root");
    write_latest(
        stale.path(),
        now() - chrono::Duration::minutes(24 * 60 + 1),
        Some(now()),
        Some("abc123"),
    );
    assert_gate_failed(&check(stale.path()), "stale");

    // Verified and 23 hours old: the gate passes.
    let fresh = tempfile::tempdir().expect("backup root");
    write_latest(
        fresh.path(),
        now() - chrono::Duration::hours(23),
        Some(now()),
        Some("abc123"),
    );
    let run = check(fresh.path());
    assert_eq!(
        run.status,
        Some(0),
        "a 23 hour verified backup passes; stderr: {}",
        run.stderr
    );
    let event = last_event(&run.stdout);
    assert_eq!(event["event"], "backup_ok", "{event}");
    assert_eq!(event["set_id"], "t13-test-set", "{event}");
    let age = event["age_hours"].as_f64().expect("age_hours is a number");
    assert!(
        (22.5..=23.5).contains(&age),
        "age_hours is about 23, got {age}"
    );
}

#[test]
fn backup_gate_rejects_future_marker() {
    // A marker dated more than five minutes ahead of this host's clock cannot be trusted.
    let future = tempfile::tempdir().expect("backup root");
    write_latest(
        future.path(),
        now() + chrono::Duration::minutes(10),
        Some(now()),
        Some("abc123"),
    );
    let run = check(future.path());
    assert_eq!(
        run.status,
        Some(3),
        "a marker 10 minutes in the future fails the gate; stderr: {}",
        run.stderr
    );
    let event = last_event(&run.stdout);
    assert_eq!(event["event"], "backup_gate_failed", "{event}");
    let reason = event["reason"].as_str().unwrap_or_default();
    assert!(
        ["missing", "unverified", "stale"].contains(&reason),
        "the failure reason is one of the gate's reasons: {event}"
    );

    // Within the five minute allowance, the same marker passes.
    let skewed = tempfile::tempdir().expect("backup root");
    write_latest(
        skewed.path(),
        now() + chrono::Duration::minutes(2),
        Some(now()),
        Some("abc123"),
    );
    let run = check(skewed.path());
    assert_eq!(
        run.status,
        Some(0),
        "a marker 2 minutes ahead passes; stderr: {}",
        run.stderr
    );
}
