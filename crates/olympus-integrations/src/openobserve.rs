//! Release signals read from OpenObserve.

use std::{collections::HashMap, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use olympus_app::release::observe::{
    ObservationSource, RawSample, SampleKind, SourceError, SourceQuery,
};
use olympus_domain::release::observe::{RequestPoint, error_ratios};
use reqwest::{Client, Url, header::AUTHORIZATION, redirect::Policy};
use serde_json::{Value, json};

use crate::settings::SettingsError;

const URL_VAR: &str = "OLYMPUS_OPENOBSERVE_URL";
const ORG_VAR: &str = "OLYMPUS_OPENOBSERVE_ORG";
const AUTH_VAR: &str = "OLYMPUS_OPENOBSERVE_AUTH";
const DEFAULT_ORG: &str = "default";
const TIMEOUT: Duration = Duration::from_secs(10);
const PAGE_SIZE: u32 = 10_000;
/// How far before the range the request counters are read, to have a baseline.
const BASELINE_SECS: i64 = 120;
/// A minute is complete once it has ended and its late reports had 30 s to arrive.
const BUCKET_CLOSED_SECS: i64 = 60 + 30;

/// Where OpenObserve is and how to sign in. `auth` is secret.
pub struct OpenObserveConfig {
    pub base_url: String,
    pub org: String,
    pub auth: String,
}

impl OpenObserveConfig {
    /// `None` when no address is set.
    pub fn from_lookup(
        get: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Option<Self>, SettingsError> {
        let set = |name| get(name).filter(|value| !value.is_empty());
        let Some(base_url) = set(URL_VAR) else {
            return Ok(None);
        };
        let http = Url::parse(&base_url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
        if !http {
            return Err(SettingsError::Invalid(URL_VAR));
        }
        Ok(Some(Self {
            base_url,
            org: set(ORG_VAR).unwrap_or_else(|| DEFAULT_ORG.to_owned()),
            auth: set(AUTH_VAR).ok_or(SettingsError::Missing(AUTH_VAR))?,
        }))
    }
}

pub struct OpenObserveSource {
    config: OpenObserveConfig,
    client: Client,
}

/// The names go into SQL text, so nothing but a Kubernetes name is accepted.
fn check_name(name: &str) -> Result<(), SourceError> {
    let valid = (1..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if valid {
        Ok(())
    } else {
        Err(SourceError::BadResponse(
            "the target is not a Kubernetes name".into(),
        ))
    }
}

fn bad(field: &str) -> SourceError {
    SourceError::BadResponse(format!("a hit has no valid {field}"))
}

fn text<'a>(hit: &'a Value, field: &str) -> Result<&'a str, SourceError> {
    hit[field].as_str().ok_or_else(|| bad(field))
}

fn number(hit: &Value, field: &str) -> Result<f64, SourceError> {
    let value = &hit[field];
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .ok_or_else(|| bad(field))
}

fn timestamp(hit: &Value) -> Result<DateTime<Utc>, SourceError> {
    hit["_timestamp"]
        .as_i64()
        .and_then(DateTime::from_timestamp_micros)
        .ok_or_else(|| bad("_timestamp"))
}

fn sample(
    query: &SourceQuery,
    kind: SampleKind,
    observed_at: DateTime<Utc>,
    value: f64,
) -> RawSample {
    RawSample {
        kind,
        observed_at,
        value,
        namespace: query.namespace.clone(),
        deployment: query.deployment.clone(),
        series: String::new(),
        image_digest: None,
    }
}

impl OpenObserveSource {
    pub fn new(config: OpenObserveConfig) -> Result<Self, SourceError> {
        let client = Client::builder()
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .build()
            .map_err(|error| SourceError::Unavailable(error.to_string()))?;
        Ok(Self { config, client })
    }

    async fn search(
        &self,
        sql: String,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Vec<Value>, SourceError> {
        let unavailable =
            |error: reqwest::Error| SourceError::Unavailable(error.without_url().to_string());
        let url = format!(
            "{}/api/{}/_search?type=metrics",
            self.config.base_url.trim_end_matches('/'),
            self.config.org
        );
        let body = json!({"query":{"sql":sql,"start_time":since.timestamp_micros(),
            "end_time":until.timestamp_micros(),"from":0,"size":PAGE_SIZE}});
        let response = self
            .client
            .post(url)
            .header(AUTHORIZATION, &self.config.auth)
            .json(&body)
            .send()
            .await
            .map_err(unavailable)?;
        let status = response.status();
        if !status.is_success() {
            return Err(SourceError::Unavailable(format!("status {status}")));
        }
        let mut answer: Value = response.json().await.map_err(unavailable)?;
        match answer["hits"].take() {
            Value::Array(hits) => Ok(hits),
            _ => Err(SourceError::BadResponse("no hits array".into())),
        }
    }

    async fn generations(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        let sql = format!(
            "SELECT _timestamp, value FROM \"kube_deployment_status_observed_generation\" WHERE namespace = '{}' AND deployment = '{}'",
            query.namespace, query.deployment
        );
        let hits = self.search(sql, query.since, query.until).await?;
        hits.iter()
            .map(|hit| {
                let value = number(hit, "value")?;
                Ok(sample(
                    query,
                    SampleKind::Generation,
                    timestamp(hit)?,
                    value,
                ))
            })
            .collect()
    }

    /// The image digest of each `(pod, container)`.
    async fn digests(
        &self,
        query: &SourceQuery,
    ) -> Result<HashMap<(String, String), String>, SourceError> {
        let sql = format!(
            "SELECT pod, container, image_id FROM \"kube_pod_container_info\" WHERE namespace = '{}' AND pod LIKE '{}-%'",
            query.namespace, query.deployment
        );
        let hits = self.search(sql, query.since, query.until).await?;
        let mut digests = HashMap::new();
        for hit in &hits {
            let image = text(hit, "image_id")?;
            if let Some(start) = image.find("sha256:") {
                let key = (text(hit, "pod")?.into(), text(hit, "container")?.into());
                digests.insert(key, image[start..].to_owned());
            }
        }
        Ok(digests)
    }

    async fn restarts(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        let digests = self.digests(query).await?;
        let sql = format!(
            "SELECT _timestamp, pod, container, value FROM \"kube_pod_container_status_restarts_total\" WHERE namespace = '{}' AND pod LIKE '{}-%'",
            query.namespace, query.deployment
        );
        let hits = self.search(sql, query.since, query.until).await?;
        hits.iter()
            .map(|hit| {
                let (pod, container) = (text(hit, "pod")?, text(hit, "container")?);
                let value = number(hit, "value")?;
                Ok(RawSample {
                    series: format!("{pod}/{container}"),
                    image_digest: digests.get(&(pod.into(), container.into())).cloned(),
                    ..sample(query, SampleKind::Restarts, timestamp(hit)?, value)
                })
            })
            .collect()
    }

    async fn ratios(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        let sql = format!(
            "SELECT _timestamp, controller_pod, sum(value) AS total, sum(CASE WHEN status LIKE '5%' THEN value ELSE 0 END) AS errors FROM \"nginx_ingress_controller_requests\" WHERE namespace = '{}' AND ingress = '{}' GROUP BY _timestamp, controller_pod",
            query.namespace, query.deployment
        );
        let since = query.since - TimeDelta::seconds(BASELINE_SECS);
        let hits = self.search(sql, since, query.until).await?;
        let points = hits
            .iter()
            .map(|hit| {
                Ok(RequestPoint {
                    observed_at: timestamp(hit)?,
                    pod: text(hit, "controller_pod")?.to_owned(),
                    total: number(hit, "total")?,
                    errors: number(hit, "errors")?,
                })
            })
            .collect::<Result<Vec<_>, SourceError>>()?;
        Ok(error_ratios(&points)
            .into_iter()
            .filter(|(at, _)| {
                *at >= query.since && *at + TimeDelta::seconds(BUCKET_CLOSED_SECS) <= query.until
            })
            .map(|(at, ratio)| sample(query, SampleKind::ErrorRatio, at, ratio))
            .collect())
    }
}

#[async_trait]
impl ObservationSource for OpenObserveSource {
    async fn fetch(&self, query: &SourceQuery) -> Result<Vec<RawSample>, SourceError> {
        check_name(&query.namespace)?;
        check_name(&query.deployment)?;
        let mut samples = self.generations(query).await?;
        samples.extend(self.restarts(query).await?);
        samples.extend(self.ratios(query).await?);
        Ok(samples)
    }
}
