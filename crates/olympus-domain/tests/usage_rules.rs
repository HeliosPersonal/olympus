//! AC-09 pure rules of prices, the subscription share, exhaustion reasons, usage bounds,
//! estimates, quota-parked time and the
//! summary of a cost (agent-delivery T9).

use chrono::{DateTime, TimeDelta, Utc};
use olympus_domain::{
    agent_contract::{AdapterFailure, ConfigProblem, Usage},
    agent_jobs::AttemptOutcome,
    usage::{
        AttemptFigures, DEFAULT_QUOTA_WAIT_SECONDS, MAX_CHARGED_MS, MAX_PARK_RAISES,
        MAX_QUOTA_CREDIT_MS, MAX_TOKEN_COUNT, PriceProblem, Rates, bound_usage,
        estimate_usd_micros, exhaustion_of, is_complete, parse_price_list, quota_parked_ms,
        share_usd_micros, summarize, wall_exhausted,
    },
};
use serde_json::{Map, Value, json};

const MAX_RATE: u64 = 1_000_000_000;

fn rates() -> Value {
    json!({"input":3_000_000,"output":15_000_000,"cache_read":300_000,"cache_write":3_750_000})
}

fn models(count: usize) -> Value {
    let models: Map<String, Value> = (0..count)
        .map(|index| (format!("model-{index}"), rates()))
        .collect();
    Value::Object(models)
}

fn one(name: &str, rates: Value) -> Value {
    Value::Object([(name.to_owned(), rates)].into_iter().collect())
}

/// The rates of `model-0` with one field replaced, or removed for `None`.
fn with_rate(field: &str, value: Option<Value>) -> Value {
    let mut changed = rates();
    let object = changed.as_object_mut().expect("an object");
    match value {
        Some(value) => object.insert(field.to_owned(), value),
        None => object.remove(field),
    };
    one("model-0", changed)
}

#[test]
fn price_list_rules() {
    let parsed = parse_price_list(&one("claude-sonnet-5", rates()));
    let Ok(list) = parsed else {
        panic!("a valid price list is refused")
    };
    assert_eq!(list.0.len(), 1);
    let sonnet = &list.0["claude-sonnet-5"];
    assert_eq!(
        (
            sonnet.input,
            sonnet.output,
            sonnet.cache_read,
            sonnet.cache_write
        ),
        (3_000_000, 15_000_000, 300_000, 3_750_000)
    );

    // The bounds are inclusive.
    let bounds = json!({"input":0,"output":MAX_RATE,"cache_read":0,"cache_write":MAX_RATE});
    for valid in [
        models(1),
        models(50),
        one(&"m".repeat(100), rates()),
        one("m", bounds),
    ] {
        assert!(parse_price_list(&valid).is_ok(), "{valid}");
    }

    for invalid in [
        json!({}),
        models(51),
        json!([]),
        json!(null),
        json!("claude-sonnet-5"),
    ] {
        let refused = matches!(parse_price_list(&invalid), Err(PriceProblem::Models));
        assert!(refused, "{invalid}");
    }
    for invalid in [one("", rates()), one(&"m".repeat(101), rates())] {
        let refused = matches!(parse_price_list(&invalid), Err(PriceProblem::ModelName));
        assert!(refused, "{invalid}");
    }
    let mut invalid = vec![
        one("model-0", json!(1)),
        one("model-0", json!({})),
        with_rate("batch", Some(json!(1))),
    ];
    for field in ["input", "output", "cache_read", "cache_write"] {
        invalid.push(with_rate(field, None));
        for bad in [
            json!(MAX_RATE + 1),
            json!(-1),
            json!(1.5),
            json!("1"),
            json!(null),
        ] {
            invalid.push(with_rate(field, Some(bad)));
        }
    }
    for invalid in invalid {
        let refused = matches!(parse_price_list(&invalid), Err(PriceProblem::Rate));
        assert!(refused, "{invalid}");
    }
}

#[test]
fn share_rule() {
    const THIRTY_DAYS_MS: u64 = 2_592_000_000;
    assert_eq!(share_usd_micros(30_000_000, 86_400_000), 1_000_000);
    assert_eq!(share_usd_micros(30_000_000, 2_592_000), 30_000);
    assert_eq!(share_usd_micros(30_000_000, 0), 0);
    assert_eq!(share_usd_micros(0, 86_400_000), 0);
    // Rounded down.
    assert_eq!(share_usd_micros(1, THIRTY_DAYS_MS - 1), 0);
    assert_eq!(share_usd_micros(1, THIRTY_DAYS_MS), 1);
    // The largest fee over the longest charged time does not overflow.
    assert_eq!(MAX_CHARGED_MS, 8_100_000);
    assert_eq!(
        share_usd_micros(1_000_000_000_000, MAX_CHARGED_MS),
        3_125_000_000
    );
}

#[test]
fn exhaustion_rules() {
    use AttemptOutcome as O;
    let reset = "2026-12-14T12:00:00Z".parse().expect("test instant");
    for (outcome, expected) in [
        (
            O::Adapter(AdapterFailure::QuotaExhausted { reset_at: None }),
            Some("quota"),
        ),
        (
            O::Adapter(AdapterFailure::QuotaExhausted {
                reset_at: Some(reset),
            }),
            Some("quota"),
        ),
        (O::Adapter(AdapterFailure::TurnLimit), Some("turns")),
        (O::Adapter(AdapterFailure::Timeout), Some("wall_time")),
        (O::DeadlineExceeded, Some("wall_time")),
        (O::Succeeded, None),
        (O::Adapter(AdapterFailure::AuthExpired), None),
        (
            O::Adapter(AdapterFailure::Execution("agent job".into())),
            None,
        ),
        (
            O::Adapter(AdapterFailure::InvalidOutput("agent job".into())),
            None,
        ),
        (
            O::Adapter(AdapterFailure::Configuration(ConfigProblem::Invalid("job"))),
            None,
        ),
        (O::Evicted, None),
        (O::OutOfMemory, None),
        (O::ImagePullFailed, None),
        (O::PodMissing, None),
        (O::LeaseLost, None),
        (O::ClusterUnavailable, None),
        (O::Rejected, None),
        (O::Deleted, None),
    ] {
        assert_eq!(exhaustion_of(&outcome), expected, "{outcome:?}");
    }
    assert_eq!(DEFAULT_QUOTA_WAIT_SECONDS, 900);
    assert_eq!(MAX_PARK_RAISES, 20);
}

/// The prices of `claude-sonnet-5` that the acceptance tests use.
const SONNET: Rates = Rates {
    input: 3_000_000,
    output: 15_000_000,
    cache_read: 300_000,
    cache_write: 3_750_000,
};

fn reported(input: u64, output: u64, cache_read: Option<u64>, cache_write: Option<u64>) -> Usage {
    Usage::Reported {
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: cache_read,
        cache_write_tokens: cache_write,
    }
}

#[test]
fn estimate_rules() {
    let full = reported(3_000, 500, Some(1_200), Some(300));
    assert_eq!(estimate_usd_micros(&full, &SONNET), Some(17_985));
    // A missing cache count adds nothing.
    let no_read = reported(3_000, 500, None, Some(300));
    assert_eq!(estimate_usd_micros(&no_read, &SONNET), Some(17_625));
    let no_cache = reported(3_000, 500, None, None);
    assert_eq!(estimate_usd_micros(&no_cache, &SONNET), Some(16_500));
    assert_eq!(estimate_usd_micros(&Usage::Unknown, &SONNET), None);
    assert_eq!(
        estimate_usd_micros(&reported(0, 0, Some(0), Some(0)), &SONNET),
        Some(0)
    );

    // Each count is rounded up on its own.
    let cheap = Rates {
        input: 1,
        output: 1,
        cache_read: 1,
        cache_write: 1,
    };
    assert_eq!(
        estimate_usd_micros(&reported(1, 0, None, None), &cheap),
        Some(1)
    );
    assert_eq!(
        estimate_usd_micros(&reported(1, 1, Some(1), Some(1)), &cheap),
        Some(4)
    );

    // The sum saturates at the largest stored amount.
    let most = Rates {
        input: MAX_RATE,
        output: MAX_RATE,
        cache_read: MAX_RATE,
        cache_write: MAX_RATE,
    };
    let endless = reported(u64::MAX, u64::MAX, Some(u64::MAX), Some(u64::MAX));
    assert_eq!(
        estimate_usd_micros(&endless, &most),
        Some(i64::MAX.unsigned_abs())
    );
}

#[test]
fn is_complete_rule() {
    let full = reported(1, 1, Some(0), Some(0));
    assert!(is_complete(true, &full));
    assert!(!is_complete(false, &full));
    for partial in [
        reported(1, 1, None, Some(0)),
        reported(1, 1, Some(0), None),
        Usage::Unknown,
    ] {
        assert!(!is_complete(true, &partial), "{partial:?}");
    }
}

#[test]
fn huge_counts_are_clamped() {
    assert_eq!(MAX_TOKEN_COUNT, 1_000_000_000_000);
    let limit = MAX_TOKEN_COUNT;
    let endless = reported(u64::MAX, u64::MAX, Some(u64::MAX), Some(u64::MAX));
    assert_eq!(
        bound_usage(&endless),
        (reported(limit, limit, Some(limit), Some(limit)), true)
    );
    // One count over the limit is enough to say that something was cut.
    for (over, cut) in [
        (
            reported(limit + 1, 2, None, None),
            reported(limit, 2, None, None),
        ),
        (
            reported(2, limit + 1, None, None),
            reported(2, limit, None, None),
        ),
        (
            reported(2, 3, Some(limit + 1), None),
            reported(2, 3, Some(limit), None),
        ),
        (
            reported(2, 3, None, Some(limit + 1)),
            reported(2, 3, None, Some(limit)),
        ),
    ] {
        assert_eq!(bound_usage(&over), (cut, true), "{over:?}");
    }
    for kept in [
        reported(limit, limit, Some(limit), Some(limit)),
        reported(1, 2, None, None),
        Usage::Unknown,
    ] {
        assert_eq!(bound_usage(&kept), (kept.clone(), false));
    }
}

#[test]
fn quota_time_rules() {
    const HOUR_MS: u64 = 3_600_000;
    const DAY_MS: u64 = 24 * HOUR_MS;
    let t0: DateTime<Utc> = "2026-12-14T10:00:00Z".parse().expect("test instant");
    let at = |ms: u64| t0 + TimeDelta::milliseconds(i64::try_from(ms).expect("a short time"));
    let span = |from: u64, to: u64| (at(from * HOUR_MS), at(to * HOUR_MS));

    assert_eq!(quota_parked_ms(&[]), 0);
    // Overlapping parks count once, in any order.
    assert_eq!(quota_parked_ms(&[span(0, 2), span(1, 3)]), 3 * HOUR_MS);
    assert_eq!(quota_parked_ms(&[span(1, 3), span(0, 2)]), 3 * HOUR_MS);
    assert_eq!(quota_parked_ms(&[span(0, 4), span(1, 2)]), 4 * HOUR_MS);
    assert_eq!(quota_parked_ms(&[span(0, 1), span(1, 2)]), 2 * HOUR_MS);
    assert_eq!(quota_parked_ms(&[span(0, 1), span(5, 6)]), 2 * HOUR_MS);
    // A span that ends before it starts counts nothing.
    assert_eq!(quota_parked_ms(&[span(3, 1), span(5, 6)]), HOUR_MS);
    // The sum of the spans is not capped here.
    assert_eq!(
        quota_parked_ms(&[span(0, 120), span(240, 360)]),
        10 * DAY_MS
    );

    assert_eq!(MAX_QUOTA_CREDIT_MS, 7 * DAY_MS);
    let budget = 4 * HOUR_MS;
    let exhausted = |elapsed: u64, parked: u64| wall_exhausted(t0, at(elapsed), parked, budget);
    assert!(!exhausted(budget - 1, 0));
    assert!(exhausted(budget, 0));
    assert!(!exhausted(budget + HOUR_MS - 1, HOUR_MS));
    assert!(exhausted(budget + HOUR_MS, HOUR_MS));
    // Only 7 days are credited.
    assert!(!exhausted(7 * DAY_MS + budget - 1, 10 * DAY_MS));
    assert!(exhausted(7 * DAY_MS + budget, 10 * DAY_MS));
    // Parked longer than the run is old, and a clock behind the start of the run.
    assert!(!exhausted(HOUR_MS, 2 * HOUR_MS));
    assert!(!wall_exhausted(t0, t0 - TimeDelta::hours(1), 0, budget));
}

/// An attempt of a Job that nothing is known about.
fn silent() -> AttemptFigures {
    AttemptFigures {
        has_job: true,
        complete: false,
        input: None,
        output: None,
        estimate: None,
        revision: None,
        share: None,
    }
}

/// An attempt with a Job whose usage is complete and priced.
fn priced(tokens: (u64, u64), estimate: u64, revision: i32, share: u64) -> AttemptFigures {
    AttemptFigures {
        has_job: true,
        complete: true,
        input: Some(tokens.0),
        output: Some(tokens.1),
        estimate: Some(estimate),
        revision: Some(revision),
        share: Some(share),
    }
}

fn summary(attempts: &[AttemptFigures]) -> Value {
    let breakdown = summarize(attempts).expect("a summary");
    serde_json::to_value(&breakdown).expect("a breakdown serializes")
}

#[test]
fn summaries_flag_gaps() {
    assert!(summarize(&[]).is_none());
    // A sum over nothing is unknown, not zero. The JSON has these eight fields only.
    assert_eq!(
        summary(&[silent()]),
        json!({
            "input_tokens": null,
            "output_tokens": null,
            "api_equivalent_usd_micros": null,
            "allocated_share_usd_micros": null,
            "incomplete_attempts": 1,
            "unpriced_attempts": 0,
            "unshared_attempts": 1,
            "pricing_revisions": []
        })
    );

    let unpriced = AttemptFigures {
        complete: false,
        estimate: None,
        revision: None,
        share: None,
        ..priced((200, 20), 0, 0, 0)
    };
    // Without a Job there is no share to miss.
    let without_job = AttemptFigures {
        has_job: false,
        share: None,
        ..priced((1, 1), 3, 1, 0)
    };
    let charged_only = AttemptFigures {
        share: Some(4),
        ..silent()
    };
    assert_eq!(
        summary(&[
            priced((100, 10), 5, 2, 7),
            unpriced,
            without_job,
            charged_only,
            priced((0, 0), 0, 2, 0),
        ]),
        json!({
            "input_tokens": 301,
            "output_tokens": 31,
            "api_equivalent_usd_micros": 8,
            "allocated_share_usd_micros": 11,
            "incomplete_attempts": 2,
            "unpriced_attempts": 1,
            "unshared_attempts": 1,
            "pricing_revisions": [1, 2]
        })
    );

    let most = priced((u64::MAX, u64::MAX), u64::MAX, 1, u64::MAX);
    let again = priced((u64::MAX, u64::MAX), u64::MAX, 1, u64::MAX);
    let saturated = summary(&[most, again]);
    for field in [
        "input_tokens",
        "output_tokens",
        "api_equivalent_usd_micros",
        "allocated_share_usd_micros",
    ] {
        assert_eq!(saturated[field], json!(u64::MAX), "{field}");
    }
}
