//! The machine route on which the pinned producer posts release evidence.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use olympus_app::release::{EvidenceError, EvidenceOutcome, NewEvidence, ProducerIdentity};
use olympus_domain::{ids::RunId, release::EvidenceKind};
use serde_json::{Value, json};

use crate::{
    app::AppState,
    auth::{config::AuthConfig, machine::github_oidc},
    error::{error, rate_limited},
};

/// The kinds a producer may post; the pair comes only from a stored verdict.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProducerKind {
    Build,
    Tests,
    Smoke,
}

impl From<ProducerKind> for EvidenceKind {
    fn from(kind: ProducerKind) -> Self {
        match kind {
            ProducerKind::Build => Self::Build,
            ProducerKind::Tests => Self::Tests,
            ProducerKind::Smoke => Self::Smoke,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceBody {
    schema_version: u32,
    target: String,
    kind: ProducerKind,
    source_sha: String,
    image_digest: String,
    olympus_run_id: RunId,
    result: Value,
    observed_at: DateTime<Utc>,
}

fn invalid_request() -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
}

fn refusal(failure: &EvidenceError) -> Response {
    let (status, code) = match failure {
        EvidenceError::ProducerNotTrusted | EvidenceError::Forbidden => {
            (StatusCode::FORBIDDEN, "forbidden")
        }
        EvidenceError::UnknownRun => (StatusCode::NOT_FOUND, "unknown_run"),
        EvidenceError::UnknownTarget => (StatusCode::NOT_FOUND, "unknown_target"),
        EvidenceError::CandidateNotFound => (StatusCode::CONFLICT, "candidate_not_found"),
        EvidenceError::SourceMismatch => (StatusCode::CONFLICT, "source_mismatch"),
        EvidenceError::Conflict => (StatusCode::CONFLICT, "evidence_conflict"),
        EvidenceError::InvalidResult => return invalid_request(),
        EvidenceError::Simulated => (StatusCode::UNPROCESSABLE_ENTITY, "simulated_evidence"),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    error(status, code)
}

pub async fn post(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let unauthenticated = || error(StatusCode::UNAUTHORIZED, "unauthenticated");
    let Some(config) = config else {
        return unauthenticated();
    };
    let Some((claims, pin)) = github_oidc::verify(&config, &headers).await else {
        return unauthenticated();
    };
    // Both claims are strings holding an integer of at least 1.
    let positive = |claim: &Option<Value>| {
        let text = claim.as_ref()?.as_str()?;
        let number = text.parse::<u64>().ok().filter(|v| *v >= 1)?;
        Some((text.to_owned(), number))
    };
    let run_id = positive(&claims.run_id).map(|(text, _)| text);
    let run_attempt = positive(&claims.run_attempt).and_then(|(_, n)| i32::try_from(n).ok());
    let (Some(_), Some(run_id), Some(run_attempt)) = (&pin.environment, run_id, run_attempt) else {
        return unauthenticated();
    };
    let bucket = format!(
        "ci:release:{}:{}:{}:{:?}",
        pin.repository, pin.git_ref, pin.workflow, pin.environment
    );
    if let Err(retry) = config.rate_limits.consume(&bucket, 30.0, 10.0) {
        return rate_limited(retry);
    }
    let Ok(body) = serde_json::from_slice::<EvidenceBody>(&body) else {
        return invalid_request();
    };
    if body.schema_version != 1 {
        return invalid_request();
    }
    let evidence = NewEvidence {
        project: pin.project_id,
        run: body.olympus_run_id,
        target: body.target,
        kind: body.kind.into(),
        source_sha: body.source_sha,
        image_digest: body.image_digest,
        producer: ProducerIdentity {
            repository: pin.repository.clone(),
            workflow: pin.workflow.clone(),
            git_ref: pin.git_ref.clone(),
            run_id,
            run_attempt,
        },
        result: body.result,
        observed_at: body.observed_at,
    };
    match state.release.record_evidence(evidence).await {
        Ok(EvidenceOutcome::Recorded {
            candidate_id,
            qualified,
        }) => (
            StatusCode::ACCEPTED,
            Json(json!({"candidate_id":candidate_id,"status":"recorded","qualified":qualified})),
        )
            .into_response(),
        Ok(EvidenceOutcome::Duplicate { candidate_id }) => {
            Json(json!({"candidate_id":candidate_id,"status":"duplicate"})).into_response()
        }
        Err(failure) => refusal(&failure),
    }
}
