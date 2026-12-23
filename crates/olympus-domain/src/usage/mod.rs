//! Rules of provider accounts, prices, usage, the subscription share, exhaustion reasons,
//! quota-parked time and the summary of a cost.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    agent_contract::{AdapterFailure, Usage},
    agent_jobs::AttemptOutcome,
};

/// The longest time a Job is charged for: the largest wall time, deadline margin and patience.
pub const MAX_CHARGED_MS: u64 = 8_100_000;
/// How long a step or an account waits for a quota that reports no reset.
pub const DEFAULT_QUOTA_WAIT_SECONDS: i64 = 900;
/// How many parks of a step do not count against its attempt ceiling.
pub const MAX_PARK_RAISES: i64 = 20;
/// The largest token count that is stored.
pub const MAX_TOKEN_COUNT: u64 = 1_000_000_000_000;
/// The longest time parked on quota that does not count against the wall budget of a run.
pub const MAX_QUOTA_CREDIT_MS: u64 = 604_800_000;

const THIRTY_DAYS_MS: u128 = 2_592_000_000;
const MAX_MODELS: usize = 50;
const MAX_MODEL_NAME: usize = 100;
const MAX_RATE: u64 = 1_000_000_000;

/// USD micros per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rates {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

/// The rates of each model, as published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceList(pub BTreeMap<String, Rates>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PriceProblem {
    #[error("the prices are not an object of 1 to 50 models")]
    Models,
    #[error("a model name is not 1 to 100 characters")]
    ModelName,
    #[error("a model does not have exactly four rates from 0 to 1000000000")]
    Rate,
}

fn parse_rates(value: &Value) -> Option<Rates> {
    let object = value.as_object().filter(|object| object.len() == 4)?;
    let rate = |field: &str| {
        object
            .get(field)
            .and_then(Value::as_u64)
            .filter(|rate| *rate <= MAX_RATE)
    };
    Some(Rates {
        input: rate("input")?,
        output: rate("output")?,
        cache_read: rate("cache_read")?,
        cache_write: rate("cache_write")?,
    })
}

pub fn parse_price_list(value: &Value) -> Result<PriceList, PriceProblem> {
    let models = value
        .as_object()
        .filter(|models| (1..=MAX_MODELS).contains(&models.len()))
        .ok_or(PriceProblem::Models)?;
    models
        .iter()
        .map(|(name, rates)| {
            if !(1..=MAX_MODEL_NAME).contains(&name.chars().count()) {
                return Err(PriceProblem::ModelName);
            }
            let rates = parse_rates(rates).ok_or(PriceProblem::Rate)?;
            Ok((name.clone(), rates))
        })
        .collect::<Result<_, _>>()
        .map(PriceList)
}

/// The part of a monthly fee that `elapsed_ms` of a 30-day window is, rounded down.
pub fn share_usd_micros(monthly_fee_usd_micros: u64, elapsed_ms: u64) -> u64 {
    let share = u128::from(monthly_fee_usd_micros) * u128::from(elapsed_ms) / THIRTY_DAYS_MS;
    u64::try_from(share).unwrap_or(u64::MAX)
}

/// The budget or limit that a Job ran into.
pub fn exhaustion_of(outcome: &AttemptOutcome) -> Option<&'static str> {
    match outcome {
        AttemptOutcome::Adapter(AdapterFailure::QuotaExhausted { .. }) => Some("quota"),
        AttemptOutcome::Adapter(AdapterFailure::TurnLimit) => Some("turns"),
        AttemptOutcome::Adapter(AdapterFailure::Timeout) | AttemptOutcome::DeadlineExceeded => {
            Some("wall_time")
        }
        _ => None,
    }
}

/// The usage with each count cut to [`MAX_TOKEN_COUNT`], and whether one was cut. The counts
/// come from an untrusted transcript.
pub fn bound_usage(usage: &Usage) -> (Usage, bool) {
    let Usage::Reported {
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
    } = *usage
    else {
        return (Usage::Unknown, false);
    };
    let bound = |count: u64| count.min(MAX_TOKEN_COUNT);
    let bounded = Usage::Reported {
        input_tokens: bound(input_tokens),
        output_tokens: bound(output_tokens),
        cache_read_tokens: cache_read_tokens.map(bound),
        cache_write_tokens: cache_write_tokens.map(bound),
    };
    let cut = bounded != *usage;
    (bounded, cut)
}

/// The API price of the reported counts, each rounded up, at most `i64::MAX`. `None` for
/// unknown usage. A missing cache count adds nothing.
pub fn estimate_usd_micros(usage: &Usage, rates: &Rates) -> Option<u64> {
    let Usage::Reported {
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
    } = *usage
    else {
        return None;
    };
    let price = |count: u64, rate: u64| (u128::from(count) * u128::from(rate)).div_ceil(1_000_000);
    let sum = [
        price(input_tokens, rates.input),
        price(output_tokens, rates.output),
        price(cache_read_tokens.unwrap_or_default(), rates.cache_read),
        price(cache_write_tokens.unwrap_or_default(), rates.cache_write),
    ]
    .into_iter()
    .fold(0, u128::saturating_add);
    let largest = i64::MAX.unsigned_abs();
    Some(u64::try_from(sum).map_or(largest, |sum| sum.min(largest)))
}

/// Whether the Job succeeded and reported every count.
pub fn is_complete(succeeded: bool, usage: &Usage) -> bool {
    succeeded
        && matches!(
            usage,
            Usage::Reported {
                cache_read_tokens: Some(_),
                cache_write_tokens: Some(_),
                ..
            }
        )
}

/// The length of the union of the spans. A span that ends before it starts counts nothing.
pub fn quota_parked_ms(spans: &[(DateTime<Utc>, DateTime<Utc>)]) -> u64 {
    let mut spans = spans.to_vec();
    spans.sort_unstable();
    let mut counted_to = None;
    let mut total = 0_u64;
    for (from, to) in spans {
        let from = counted_to.map_or(from, |counted: DateTime<Utc>| counted.max(from));
        if to > from {
            total = total.saturating_add((to - from).num_milliseconds().unsigned_abs());
            counted_to = Some(to);
        }
    }
    total
}

/// Whether the run is out of wall time. Time parked on quota is not wall time, up to
/// [`MAX_QUOTA_CREDIT_MS`].
pub fn wall_exhausted(
    created_at: DateTime<Utc>,
    now: DateTime<Utc>,
    quota_parked_ms: u64,
    max_wall_clock_ms: u64,
) -> bool {
    let elapsed = u64::try_from((now - created_at).num_milliseconds()).unwrap_or_default();
    elapsed.saturating_sub(quota_parked_ms.min(MAX_QUOTA_CREDIT_MS)) >= max_wall_clock_ms
}

/// What is known about one attempt of a cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptFigures {
    pub has_job: bool,
    pub complete: bool,
    pub input: Option<u64>,
    pub output: Option<u64>,
    /// The API-equivalent estimate.
    pub estimate: Option<u64>,
    pub revision: Option<i32>,
    /// The allocated subscription share.
    pub share: Option<u64>,
}

/// The labelled sums of some attempts. A sum is over the known values and is `None` when
/// there is none; the counts say how much is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Breakdown {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub api_equivalent_usd_micros: Option<u64>,
    pub allocated_share_usd_micros: Option<u64>,
    pub incomplete_attempts: u32,
    pub unpriced_attempts: u32,
    pub unshared_attempts: u32,
    /// Distinct and ascending.
    pub pricing_revisions: Vec<i32>,
}

/// `None` for no attempts.
pub fn summarize(attempts: &[AttemptFigures]) -> Option<Breakdown> {
    if attempts.is_empty() {
        return None;
    }
    let sum = |figure: fn(&AttemptFigures) -> Option<u64>| {
        attempts
            .iter()
            .filter_map(figure)
            .reduce(u64::saturating_add)
    };
    let count = |missing: fn(&AttemptFigures) -> bool| {
        let found = attempts.iter().filter(|attempt| missing(attempt)).count();
        u32::try_from(found).unwrap_or(u32::MAX)
    };
    let revisions: BTreeSet<i32> = attempts.iter().filter_map(|a| a.revision).collect();
    Some(Breakdown {
        input_tokens: sum(|a| a.input),
        output_tokens: sum(|a| a.output),
        api_equivalent_usd_micros: sum(|a| a.estimate),
        allocated_share_usd_micros: sum(|a| a.share),
        incomplete_attempts: count(|a| !a.complete),
        unpriced_attempts: count(|a| a.input.is_some() && a.estimate.is_none()),
        unshared_attempts: count(|a| a.has_job && a.share.is_none()),
        pricing_revisions: revisions.into_iter().collect(),
    })
}
