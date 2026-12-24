//! The owner's preferences, quiet hours and the reminder schedule.

use chrono::{DateTime, Duration, NaiveTime, Utc};

use super::Locale;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub locale: Locale,
    /// A zone name that PostgreSQL knows.
    pub timezone: String,
    pub quiet_start: NaiveTime,
    pub quiet_end: NaiveTime,
    pub digest_time: NaiveTime,
}

fn hour(hour: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(hour, 0, 0).expect("a valid hour")
}

impl Default for Preferences {
    fn default() -> Self {
        Preferences {
            locale: Locale::En,
            timezone: "UTC".to_owned(),
            quiet_start: hour(22),
            quiet_end: hour(8),
            digest_time: hour(8),
        }
    }
}

/// Equal bounds mean no quiet hours; a start after the end spans midnight.
pub fn in_quiet_hours(local: NaiveTime, start: NaiveTime, end: NaiveTime) -> bool {
    match start.cmp(&end) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => start <= local && local < end,
        std::cmp::Ordering::Greater => local >= start || local < end,
    }
}

/// When the `n`-th reminder of a decision that waits since `since` is due: after one hour, four
/// hours and then daily.
pub fn reminder_due(since: DateTime<Utc>, n: u32) -> DateTime<Utc> {
    let hours = match n {
        0 => 0,
        1 => 1,
        _ => 4 + i64::from(n - 2) * 24,
    };
    since + Duration::hours(hours)
}

/// The number of the newest reminder that is due.
pub fn latest_reminder(since: DateTime<Utc>, now: DateTime<Utc>) -> Option<u32> {
    let hours = (now - since).num_hours();
    match hours {
        ..1 => None,
        1..4 => Some(1),
        _ => Some(u32::try_from((hours - 4) / 24 + 2).unwrap_or(u32::MAX)),
    }
}
