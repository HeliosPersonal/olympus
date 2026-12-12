# Version 1 interface — staging-evidence

ReleaseTarget {projectId, environment, namespace, sourceSha, imageDigest}; DeliveryEvidence {projectId, environment, desiredCommit, workflowRunId, observedDigest?, rollout, smoke}; rollout.status is verified, failed or unknown. Verified rollout requires a matching SHA-256 digest; failed or unknown rollout may omit it or report null. CI smoke is workload readiness; the Olympus learner journey has its own smokeRef. Olympus wraps these with taskId, runId, targetRevision and policyRevision. StagingEvidence {stagingEvidenceId, runId, taskId, projectId, releaseTarget, targetRevision, desiredCommit, workflowRunId, deliveryEvidenceRef, smokeRef, observationRef, verdict, createdAt}. Verdict enum pending|ready|blocked|inconclusive. Deploy runner inputs are server-authored. GET /api/runs/{runId}/staging-evidence returns permitted evidence and findings only. Production promotion may consume ready proof only.

Unknown fields may be ignored only when non-authoritative. Reject an unknown major version or an invalid correlation key before making any change. Consumers check organization and project scope on every read. Test the contract with synthetic fixtures.

For the HTTP projection and error statuses, see [OpenAPI](openapi.yaml). Production authorization and Secrets Management never use this interface to disclose a secret value.
