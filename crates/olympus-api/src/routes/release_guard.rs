//! The machine routes on which the pinned deploy workflow claims an approval and reports.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use olympus_app::release::approval::{
    ClaimRequest, DeployCaller, GuardError, ReportOutcome, ReportRequest,
};
use olympus_domain::release::approval::ClaimDenial;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    app::AppState,
    auth::{config::AuthConfig, machine::github_oidc},
    error::{error, rate_limited},
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaimBody {
    schema_version: u32,
    approval_id: Uuid,
    target: String,
    image_digest: String,
    source_sha: String,
    live_digest: Option<String>,
    workflow_run_id: String,
    workflow_run_attempt: i32,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Succeeded,
    Failed,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Health {
    Healthy,
    Unhealthy,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportBody {
    schema_version: u32,
    operation_key: String,
    workflow_run_id: String,
    workflow_run_attempt: i32,
    outcome: Outcome,
    observed_generation: i64,
    observed_digest: Option<String>,
    rollout_completed_at: Option<DateTime<Utc>>,
    health: Health,
    reason: Option<String>,
}

fn invalid_request() -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request")
}

fn refusal(failure: &GuardError) -> Response {
    let (status, code) = match failure {
        GuardError::Denied(denial @ ClaimDenial::ApprovalNotFound) => {
            (StatusCode::NOT_FOUND, denial.code())
        }
        GuardError::Denied(denial) => (StatusCode::CONFLICT, denial.code()),
        GuardError::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
        GuardError::OperationNotFound => (StatusCode::NOT_FOUND, "operation_not_found"),
        GuardError::OperationMismatch => (StatusCode::CONFLICT, "operation_mismatch"),
        GuardError::Storage(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    error(status, code)
}

/// The workflow run and attempt that the verified token names.
struct TokenRun {
    id: Option<Value>,
    attempt: Option<Value>,
}

impl TokenRun {
    /// A body may only speak for the run of its own token. Both claims are strings.
    fn is(&self, run_id: &str, attempt: i32) -> bool {
        let text =
            |claim: &Option<Value>| claim.as_ref().and_then(Value::as_str).map(str::to_owned);
        text(&self.id).as_deref() == Some(run_id)
            && text(&self.attempt) == Some(attempt.to_string())
    }
}

/// Verifies the token, takes from the rate limit and only then reads the body.
async fn admit<T: DeserializeOwned>(
    config: Option<Extension<AuthConfig>>,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(DeployCaller, TokenRun, T), Response> {
    let unauthenticated = || error(StatusCode::UNAUTHORIZED, "unauthenticated");
    let Some(config) = config else {
        return Err(unauthenticated());
    };
    let Some((claims, pin)) = github_oidc::verify(&config, headers).await else {
        return Err(unauthenticated());
    };
    let bucket = format!(
        "release:deploy:{}:{}:{}:{:?}",
        pin.repository, pin.git_ref, pin.workflow, pin.environment
    );
    if let Err(retry) = config.rate_limits.consume(&bucket, 30.0, 10.0) {
        return Err(rate_limited(retry));
    }
    let body = serde_json::from_slice(body).map_err(|_| invalid_request())?;
    let caller = DeployCaller {
        project: pin.project_id,
        repository: pin.repository.clone(),
        workflow: pin.workflow.clone(),
        git_ref: pin.git_ref.clone(),
        environment: pin.environment.clone(),
    };
    let run = TokenRun {
        id: claims.run_id,
        attempt: claims.run_attempt,
    };
    Ok((caller, run, body))
}

fn is_workflow_run(run_id: &str, attempt: i32) -> bool {
    !run_id.is_empty() && run_id.bytes().all(|b| b.is_ascii_digit()) && attempt >= 1
}

pub async fn claim(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (caller, run, body) = match admit::<ClaimBody>(config, &headers, &body).await {
        Ok(admitted) => admitted,
        Err(response) => return response,
    };
    if body.schema_version != 1
        || !is_workflow_run(&body.workflow_run_id, body.workflow_run_attempt)
    {
        return invalid_request();
    }
    if !run.is(&body.workflow_run_id, body.workflow_run_attempt) {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let request = ClaimRequest {
        approval_id: body.approval_id,
        target: body.target,
        image_digest: body.image_digest,
        source_sha: body.source_sha,
        live_digest: body.live_digest,
        workflow_run_id: body.workflow_run_id,
        workflow_run_attempt: body.workflow_run_attempt,
    };
    match state.approval.claim(&caller, request).await {
        Ok(claimed) => {
            let status = if claimed.already {
                "already_claimed"
            } else {
                "claimed"
            };
            let mut answer = json!(claimed);
            answer["status"] = json!(status);
            Json(answer).into_response()
        }
        Err(failure) => refusal(&failure),
    }
}

pub async fn report(
    State(state): State<AppState>,
    config: Option<Extension<AuthConfig>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let (caller, run, body) = match admit::<ReportBody>(config, &headers, &body).await {
        Ok(admitted) => admitted,
        Err(response) => return response,
    };
    if body.schema_version != 1
        || !is_workflow_run(&body.workflow_run_id, body.workflow_run_attempt)
    {
        return invalid_request();
    }
    if !run.is(&body.workflow_run_id, body.workflow_run_attempt) {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let report = ReportRequest {
        operation_key: body.operation_key,
        workflow_run_id: body.workflow_run_id,
        workflow_run_attempt: body.workflow_run_attempt,
        succeeded: matches!(body.outcome, Outcome::Succeeded),
        observed_generation: body.observed_generation,
        observed_digest: body.observed_digest,
        rollout_completed_at: body.rollout_completed_at,
        healthy: matches!(body.health, Health::Healthy),
        reason: body.reason,
    };
    let status = match state.approval.report(&caller, report).await {
        Ok(ReportOutcome::Confirmed) => "confirmed",
        Ok(ReportOutcome::Failed) => "failed",
        Ok(ReportOutcome::Duplicate) => "duplicate",
        Err(failure) => return refusal(&failure),
    };
    Json(json!({ "status": status })).into_response()
}
