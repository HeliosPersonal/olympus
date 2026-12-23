//! AC-09 pure rules of prices, the subscription share and exhaustion reasons (agent-delivery T9).

use olympus_domain::{
    agent_contract::{AdapterFailure, ConfigProblem},
    agent_jobs::AttemptOutcome,
    usage::{
        DEFAULT_QUOTA_WAIT_SECONDS, MAX_CHARGED_MS, MAX_PARK_RAISES, PriceProblem, exhaustion_of,
        parse_price_list, share_usd_micros,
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
