//! What the Kubernetes API says about a Job and its pods.

use chrono::{DateTime, Utc};
use olympus_domain::agent_jobs::{JobCondition, JobObservation, PodObservation, Terminated};
use serde_json::Value;

const CONTAINER: &str = "agent";
/// The sidecar of an agent Job: it is stopped with the pod, so its state says nothing.
const SIDECAR: &str = "sandbox";

/// `None` when a creation time or an exit code is missing.
pub(super) fn job_observation(job: &Value, pods: &Value) -> Option<JobObservation> {
    let pods = pods["items"].as_array()?;
    let pods: Vec<PodObservation> = pods.iter().map(pod_observation).collect::<Option<_>>()?;
    Some(JobObservation {
        created_at: created_at(job)?,
        condition: condition(job),
        pod: pods.into_iter().max_by_key(|pod| pod.created_at),
    })
}

fn created_at(object: &Value) -> Option<DateTime<Utc>> {
    let at = object["metadata"]["creationTimestamp"].as_str()?;
    Some(DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&Utc))
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// The final condition of the Job. `FailureTarget` and others come before the end.
fn condition(job: &Value) -> Option<JobCondition> {
    let conditions = job["status"]["conditions"].as_array()?;
    conditions
        .iter()
        .filter(|condition| condition["status"] == "True")
        .find_map(|condition| match condition["type"].as_str()? {
            "Complete" => Some(JobCondition::Complete),
            "Failed" => Some(JobCondition::Failed {
                reason: text(&condition["reason"]).unwrap_or_default(),
            }),
            _ => None,
        })
}

fn pod_observation(pod: &Value) -> Option<PodObservation> {
    let status = &pod["status"];
    // An init container that waits or failed holds back the container of the Job.
    let held_back = status["initContainerStatuses"].as_array().and_then(|all| {
        all.iter().find(|container| {
            let state = &container["state"];
            let exit_code = state["terminated"]["exitCode"].as_i64();
            container["name"] != SIDECAR
                && (!state["waiting"].is_null() || exit_code.is_some_and(|code| code != 0))
        })
    });
    let state = held_back
        .or_else(|| {
            let all = status["containerStatuses"].as_array()?;
            all.iter().find(|container| container["name"] == CONTAINER)
        })
        .map_or(&Value::Null, |container| &container["state"]);
    let terminated = match &state["terminated"] {
        Value::Null => None,
        ended => Some(Terminated {
            exit_code: i32::try_from(ended["exitCode"].as_i64()?).ok()?,
            reason: text(&ended["reason"]),
            message: text(&ended["message"]),
        }),
    };
    Some(PodObservation {
        created_at: created_at(pod)?,
        evicted: status["reason"] == "Evicted",
        waiting_reason: text(&state["waiting"]["reason"]),
        terminated,
    })
}
