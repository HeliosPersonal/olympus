// reason: test code may read the environment and the wall clock
#![allow(clippy::disallowed_methods)]
//! Unit tests for `ManualClock` and `SystemClock` (T1).

use std::sync::Arc;

use chrono::{Duration, TimeZone, Utc};
use olympus_domain::{clock::Clock, clock::SharedClock};
use olympus_platform::clock::SystemClock;
use olympus_testkit::ManualClock;

fn start() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0)
        .single()
        .expect("fixed test date must be valid")
}

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn manual_clock_reports_its_initial_time() {
    let clock = ManualClock::new(start());
    assert_eq!(clock.now(), start());
}

#[test]
fn manual_clock_set_replaces_the_time() {
    let clock = ManualClock::new(start());
    let later = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
    clock.set(later);
    assert_eq!(clock.now(), later);
}

#[test]
fn manual_clock_advance_moves_forward_by_the_duration() {
    let clock = ManualClock::new(start());
    clock.advance(Duration::seconds(90));
    assert_eq!(clock.now(), start() + Duration::seconds(90));
    clock.advance(Duration::seconds(10));
    assert_eq!(clock.now(), start() + Duration::seconds(100));
}

#[test]
fn manual_clock_is_shareable_as_a_clock() {
    assert_send_sync::<ManualClock>();
    let shared: SharedClock = Arc::new(ManualClock::new(start()));
    assert_eq!(shared.now(), start());
}

#[test]
fn system_clock_reads_wall_time() {
    let before = Utc::now();
    let now = SystemClock.now();
    let after = Utc::now();
    assert!(
        before <= now && now <= after,
        "SystemClock must track wall time"
    );
}
