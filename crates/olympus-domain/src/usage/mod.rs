//! Rules of provider accounts, prices, the subscription share and exhaustion reasons.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{agent_contract::AdapterFailure, agent_jobs::AttemptOutcome};

/// The longest time a Job is charged for: the largest wall time, deadline margin and patience.
pub const MAX_CHARGED_MS: u64 = 8_100_000;
/// How long a step or an account waits for a quota that reports no reset.
pub const DEFAULT_QUOTA_WAIT_SECONDS: i64 = 900;
/// How many parks of a step do not count against its attempt ceiling.
pub const MAX_PARK_RAISES: i64 = 20;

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
