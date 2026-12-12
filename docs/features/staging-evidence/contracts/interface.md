# Version 1 interface — staging-evidence

## Authenticated CI intake

Validate `DeliveryEvidenceIntake` against [OpenAPI components](openapi.yaml), then authenticate the producing and deployment workflow context through the scoped GitHub adapter. The artifact includes schema version, project, staging environment, namespace, desired commit, rollout workflow run ID, producer workflow run ID, source SHA, image digest, target revision, rollout status, workload readiness result and capture time. Correlate each field with the pinned intent and verified producer run. Never accept a public UI response as CI evidence. Verify equality of the observed and intended digests as a business rule in addition to validating both digest shapes.

A verified rollout must include an authoritative workload generation and observed digest. Failed and unknown observations may omit those fields or send null. Target revision is a non-empty opaque string matched exactly. An integer revision is invalid at intake. Distinguish workload generation from configured target revision. Generation must change for a replacement or redeploy, including when both workloads run the same digest. The adapter verifies its derivation from authoritative workload identity rather than telemetry labels supplied by a caller. A reachable deployment that does not supply authoritative identity remains inconclusive.

## Run evidence, smoke and observation

ReleaseTarget {projectId, environment, namespace, sourceSha, imageDigest}; Olympus associates taskId, runId, targetRevision and policyRevision. Stage evidence pins smokeProfileId and smokeProfileRevision resolved from the registered project at run start. The profile names an approved fixture and required assertions. Constant Learning uses an isolated learner journey. A supported starter uses its approved application fixture. CI workload readiness is a separate signal, never a substitute for the project smoke result.

Check authoritative current digest and target generation at the start of the observation, when sampling and immediately before the final verdict. Each accepted sample includes that digest and generation. Unavailable identity or missing coverage remains inconclusive. A replacement closes the old window as superseded and creates a finding; healthy samples from the replacement do not count for the old candidate. A replacement after readiness supersedes the older ready evidence for future promotion, while preserving the original verdict and audit.

## Redacted workspace projection

StagingEvidence {stagingEvidenceId, runId, taskId, projectId, releaseTarget, targetRevision, desiredCommit, workflowRunId, deliveryEvidenceRef, smokeProfileId, smokeProfileRevision, smokeRef, targetGeneration, observationRef, verdict, createdAt}. Verdict enum pending|ready|blocked|inconclusive. Deploy runner inputs are server-authored. GET /api/runs/{runId}/staging-evidence returns permitted evidence and findings only. Production promotion may consume current ready proof only. Authenticate and enforce workspace and project scope on every read. Do not expose raw CI payloads, unredacted command output, or secret values.

Reject an unknown major version or an invalid correlation key before making any change. Test the contract with synthetic fixtures.
