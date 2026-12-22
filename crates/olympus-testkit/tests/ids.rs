//! Acceptance test for the time-ordered identifiers the test harness hands out (moved from olympus-core).

#![allow(clippy::disallowed_methods)] // reason: test code sleeps to order UUIDv7 values

use olympus_testkit::new_id;

#[test]
fn ids_are_uuid_v7() {
    let mut previous = new_id();
    assert_eq!(previous.get_version_num(), 7);
    for _ in 0..1000 {
        std::thread::sleep(std::time::Duration::from_millis(1));
        let next = new_id();
        assert_eq!(next.get_version_num(), 7);
        assert!(next > previous);
        previous = next;
    }
}
