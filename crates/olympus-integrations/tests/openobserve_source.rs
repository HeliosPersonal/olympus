//! constant-learning-poc T8, AC-08: the OpenObserve signal adapter, served by an in-process fixture.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::{DateTime, Duration, TimeZone, Utc};
use olympus_app::release::observe::{
    ObservationSource, RawSample, SampleKind, SourceError, SourceQuery,
};
use olympus_integrations::{
    openobserve::{OpenObserveConfig, OpenObserveSource},
    settings::SettingsError,
};
use serde_json::{Value, json};
use tokio::net::TcpListener;

const NAMESPACE: &str = "apps-production";
const DEPLOYMENT: &str = "constant-learning";
const AUTH: &str = "Basic dGVzdDp0ZXN0";
const POD: &str = "constant-learning-7d9f8c6b5-abc12";
const DIGEST: &str = "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

const GENERATION: &str =
    include_str!("../../../contracts/release/openobserve/generation.response.json");
const POD_INFO: &str =
    include_str!("../../../contracts/release/openobserve/pod-info.response.json");
const RESTARTS: &str =
    include_str!("../../../contracts/release/openobserve/restarts.response.json");
const REQUESTS: &str =
    include_str!("../../../contracts/release/openobserve/requests.response.json");

/// One request the fixture server received.
#[derive(Clone)]
struct Received {
    org: String,
    query: Option<String>,
    authorization: Option<String>,
    body: Value,
}

/// The fixture server state: what it answers and what it recorded.
struct Server {
    answer: Answer,
    /// Replaces the ingress request hits when set.
    ingress: Option<Value>,
    received: Mutex<Vec<Received>>,
}

#[derive(Clone, Copy)]
enum Answer {
    Normal,
    Status(u16),
    NoHits,
}

async fn search(
    State(server): State<Arc<Server>>,
    Path(org): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let sql = body["query"]["sql"].as_str().unwrap_or_default().to_owned();
    let (start, end) = (
        body_micros(&body, "start_time"),
        body_micros(&body, "end_time"),
    );
    server.received.lock().expect("lock").push(Received {
        org,
        query: query.get("type").map(|kind| format!("type={kind}")),
        authorization: headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        body,
    });
    match server.answer {
        Answer::Status(code) => {
            return (StatusCode::from_u16(code).expect("status"), "boom").into_response();
        }
        Answer::NoHits => return Json(json!({"total": 0})).into_response(),
        Answer::Normal => {}
    }
    let fixture = if sql.contains("kube_deployment_status_observed_generation") {
        GENERATION
    } else if sql.contains("kube_pod_container_info") {
        POD_INFO
    } else if sql.contains("kube_pod_container_status_restarts_total") {
        RESTARTS
    } else {
        REQUESTS
    };
    let mut value: Value = match (&server.ingress, fixture == REQUESTS) {
        (Some(ingress), true) => ingress.clone(),
        _ => serde_json::from_str(fixture).expect("fixture json"),
    };
    // Like OpenObserve, answer only the hits inside the query's time range.
    if let Some(hits) = value["hits"].as_array_mut() {
        hits.retain(|hit| match hit["_timestamp"].as_i64() {
            Some(at) => at >= start && at <= end,
            None => true,
        });
    }
    Json(value).into_response()
}

fn body_micros(body: &Value, key: &str) -> i64 {
    body["query"][key].as_i64().unwrap_or(i64::MIN)
}

/// Starts the fixture server on a free loopback port and returns its base URL.
async fn start(answer: Answer) -> (String, Arc<Server>) {
    start_with(answer, None).await
}

/// [`start`] with the ingress request hits replaced by `ingress`.
async fn start_with(answer: Answer, ingress: Option<Value>) -> (String, Arc<Server>) {
    let server = Arc::new(Server {
        answer,
        ingress,
        received: Mutex::new(Vec::new()),
    });
    let app = Router::new()
        .route("/api/{org}/_search", post(search))
        .with_state(server.clone());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener
        .set_nonblocking(true)
        .expect("non-blocking listener");
    let address = listener.local_addr().expect("address");
    // The fixture serves on a thread of its own, so the test runtime spawns nothing.
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("fixture runtime");
        runtime.block_on(async move {
            let listener = TcpListener::from_std(listener).expect("fixture listener");
            axum::serve(listener, app).await.expect("serve");
        });
    });
    (format!("http://{address}"), server)
}

fn config(base_url: String) -> OpenObserveConfig {
    OpenObserveConfig {
        base_url,
        org: "default".into(),
        auth: AUTH.into(),
    }
}

fn base() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 26, 12, 0, 0).unwrap()
}

fn query(namespace: &str, deployment: &str) -> SourceQuery {
    SourceQuery {
        namespace: namespace.into(),
        deployment: deployment.into(),
        since: base(),
        until: base() + Duration::seconds(600),
    }
}

fn of_kind(samples: &[RawSample], kind: SampleKind) -> Vec<&RawSample> {
    samples.iter().filter(|s| s.kind == kind).collect()
}

#[tokio::test]
async fn fetch_maps_all_streams() {
    let (url, _server) = start(Answer::Normal).await;
    let source = OpenObserveSource::new(config(url)).expect("source");
    let samples = source
        .fetch(&query(NAMESPACE, DEPLOYMENT))
        .await
        .expect("fetch");

    let generation = of_kind(&samples, SampleKind::Generation);
    assert_eq!(generation.len(), 3, "{samples:?}");
    assert!(
        generation
            .iter()
            .all(|s| s.value == 7.0 && s.series.is_empty())
    );
    assert!(
        generation
            .iter()
            .all(|s| s.namespace == NAMESPACE && s.deployment == DEPLOYMENT)
    );

    let restarts = of_kind(&samples, SampleKind::Restarts);
    assert_eq!(restarts.len(), 3, "{samples:?}");
    let ratios = of_kind(&samples, SampleKind::ErrorRatio);
    assert_eq!(ratios.len(), 1, "{samples:?}");
    assert_eq!(ratios[0].observed_at, base() + Duration::seconds(60));
    assert_eq!(ratios[0].value, 15.0 / 200.0);
    assert!(ratios[0].image_digest.is_none());
}

#[tokio::test]
async fn fetch_sends_auth_and_validated_sql() {
    let (url, server) = start(Answer::Normal).await;
    let source = OpenObserveSource::new(config(url)).expect("source");
    source
        .fetch(&query(NAMESPACE, DEPLOYMENT))
        .await
        .expect("fetch");

    let received = server.received.lock().expect("lock").clone();
    assert_eq!(received.len(), 4, "one search per stream");
    for request in &received {
        assert_eq!(request.org, "default");
        assert_eq!(request.query.as_deref(), Some("type=metrics"));
        assert_eq!(request.authorization.as_deref(), Some(AUTH));
        assert_eq!(request.body["query"]["from"], 0);
        assert_eq!(request.body["query"]["size"], 10_000);
    }
    let sql_of = |table: &str| {
        received
            .iter()
            .map(|r| {
                r.body["query"]["sql"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .find(|sql| sql.contains(table))
            .unwrap_or_else(|| panic!("no search of {table}"))
    };
    assert_eq!(
        sql_of("kube_deployment_status_observed_generation"),
        format!(
            "SELECT _timestamp, value FROM \"kube_deployment_status_observed_generation\" WHERE namespace = '{NAMESPACE}' AND deployment = '{DEPLOYMENT}'"
        )
    );
    assert!(
        sql_of("nginx_ingress_controller_requests")
            .contains("WHERE namespace = 'apps-production' AND ingress = 'constant-learning'")
    );

    let micros = |at: DateTime<Utc>| at.timestamp_micros();
    let generation_request = received
        .iter()
        .find(|r| {
            r.body["query"]["sql"]
                .as_str()
                .unwrap_or_default()
                .contains("observed_generation")
        })
        .expect("generation search");
    assert_eq!(
        generation_request.body["query"]["start_time"],
        micros(base())
    );
    assert_eq!(
        generation_request.body["query"]["end_time"],
        micros(base() + Duration::seconds(600))
    );
    let requests_search = received
        .iter()
        .find(|r| {
            r.body["query"]["sql"]
                .as_str()
                .unwrap_or_default()
                .contains("controller_pod")
        })
        .expect("requests search");
    assert_eq!(
        requests_search.body["query"]["start_time"],
        micros(base() - Duration::seconds(120))
    );
}

#[tokio::test]
async fn restarts_get_the_digest_of_their_pod() {
    let (url, _server) = start(Answer::Normal).await;
    let source = OpenObserveSource::new(config(url)).expect("source");
    let samples = source
        .fetch(&query(NAMESPACE, DEPLOYMENT))
        .await
        .expect("fetch");
    let restarts = of_kind(&samples, SampleKind::Restarts);

    let matched: Vec<&RawSample> = restarts
        .iter()
        .copied()
        .filter(|s| s.series == format!("{POD}/app"))
        .collect();
    assert_eq!(matched.len(), 2, "{restarts:?}");
    assert!(
        matched
            .iter()
            .all(|s| s.image_digest.as_deref() == Some(DIGEST))
    );

    let unmatched: Vec<&RawSample> = restarts
        .iter()
        .copied()
        .filter(|s| s.series.starts_with("constant-learning-old-"))
        .collect();
    assert_eq!(unmatched.len(), 1, "{restarts:?}");
    assert!(unmatched[0].image_digest.is_none());
}

#[tokio::test]
async fn bad_name_is_refused_before_request() {
    let (url, server) = start(Answer::Normal).await;
    let source = OpenObserveSource::new(config(url)).expect("source");
    for (namespace, deployment) in [
        ("Apps_Production", DEPLOYMENT),
        ("apps-production'; DROP", DEPLOYMENT),
        (NAMESPACE, "constant learning"),
        (NAMESPACE, ""),
    ] {
        let error = source
            .fetch(&query(namespace, deployment))
            .await
            .expect_err("a bad name must fail");
        assert!(matches!(error, SourceError::BadResponse(_)), "{error:?}");
    }
    assert!(server.received.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn error_status_and_missing_hits_fail() {
    let (url, _server) = start(Answer::Status(500)).await;
    let source = OpenObserveSource::new(config(url)).expect("source");
    source
        .fetch(&query(NAMESPACE, DEPLOYMENT))
        .await
        .expect_err("a 500 fails the whole fetch");

    let (url, _server) = start(Answer::NoHits).await;
    let source = OpenObserveSource::new(config(url)).expect("source");
    source
        .fetch(&query(NAMESPACE, DEPLOYMENT))
        .await
        .expect_err("an answer without hits fails the whole fetch");
}

#[test]
fn config_requires_auth_and_http_url() {
    let lookup = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    };

    // An empty or absent URL means there is no source.
    let none = OpenObserveConfig::from_lookup(&lookup(&[])).expect("no url is not an error");
    assert!(none.is_none());

    let missing_auth = OpenObserveConfig::from_lookup(&lookup(&[(
        "OLYMPUS_OPENOBSERVE_URL",
        "https://openobserve.internal",
    )]));
    assert!(matches!(
        missing_auth,
        Err(SettingsError::Missing("OLYMPUS_OPENOBSERVE_AUTH"))
    ));

    let not_http = OpenObserveConfig::from_lookup(&lookup(&[
        ("OLYMPUS_OPENOBSERVE_URL", "ftp://openobserve.internal"),
        ("OLYMPUS_OPENOBSERVE_AUTH", AUTH),
    ]));
    assert!(matches!(
        not_http,
        Err(SettingsError::Invalid("OLYMPUS_OPENOBSERVE_URL"))
    ));

    let set = OpenObserveConfig::from_lookup(&lookup(&[
        ("OLYMPUS_OPENOBSERVE_URL", "https://openobserve.internal"),
        ("OLYMPUS_OPENOBSERVE_AUTH", AUTH),
    ]))
    .expect("valid settings")
    .expect("a source");
    assert_eq!(set.org, "default");
    assert_eq!(set.auth, AUTH);
}

#[tokio::test]
async fn incomplete_minute_bucket_is_not_stored() {
    // The minute 12:01 holds two ingress reports: 12:01:10 is clean, 12:01:50 has the 10 errors.
    let micros = |seconds: i64| (base() + Duration::seconds(seconds)).timestamp_micros();
    let ingress = json!({"hits":[
        {"_timestamp": micros(0), "controller_pod": "ingress-a", "total": 100, "errors": 0},
        {"_timestamp": micros(70), "controller_pod": "ingress-a", "total": 150, "errors": 0},
        {"_timestamp": micros(110), "controller_pod": "ingress-a", "total": 200, "errors": 10},
    ]});
    let (url, _server) = start_with(Answer::Normal, Some(ingress)).await;
    let source = OpenObserveSource::new(config(url)).expect("source");

    // At 12:01:30 the minute is still open: the lag of 30 s has not passed, so no ratio yet.
    let early = SourceQuery {
        until: base() + Duration::seconds(90),
        ..query(NAMESPACE, DEPLOYMENT)
    };
    let samples = source.fetch(&early).await.expect("early fetch");
    assert!(
        of_kind(&samples, SampleKind::ErrorRatio).is_empty(),
        "{samples:?}"
    );

    // At 12:02:45 the minute is complete, and the late errors count: 10 of 100 requests.
    let complete = SourceQuery {
        until: base() + Duration::seconds(165),
        ..query(NAMESPACE, DEPLOYMENT)
    };
    let samples = source.fetch(&complete).await.expect("complete fetch");
    let ratios = of_kind(&samples, SampleKind::ErrorRatio);
    assert_eq!(ratios.len(), 1, "{samples:?}");
    assert_eq!(ratios[0].observed_at, base() + Duration::seconds(60));
    assert!((ratios[0].value - 0.1).abs() < 1e-9, "{ratios:?}");
}
