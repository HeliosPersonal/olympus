# Helios staging delivery contract

| Input | Authority | Validation |
|---|---|---|
| projectId, environment, namespace, targetRevision | Helios Git record at desiredCommit | Required. targetRevision is an opaque non-empty string and must match exactly. Environment must be staging for the pilot and must match the configured namespace and credential references. |
| sourceSha, imageDigest, producerWorkflowRunId | Constant Learning CI | Immutable SHA and sha256 digest. Verify from the successful producer run. |
| runId, workflowRevision | Olympus | Optional for the isolated integration pilot; required to correlate an Olympus task. |
| operationKey | Helios workflow / dispatch adapter | Use project, environment and immutable desiredCommit. Review existing outcome before replay. |

The originating workflow emits one redacted record with schemaVersion 1, projectId, environment, namespace, desiredCommit, workflowRunId (rollout), producerWorkflowRunId (staging-only build), sourceSha, imageDigest, targetRevision, observedDigest, targetGeneration, rollout, smoke and capturedAt. The record carries runId and workflowRevision together when available. Olympus verifies the authenticated CI and observed target identity before declaring staging verified.

- rollout.status is verified, failed or unknown. Verified rollout requires observedDigest to equal imageDigest and targetGeneration from the authoritative workload observation. Failed or unknown rollout may omit either observed field, or report null. Target generation is an opaque workload identity covering replacements and rollouts; it is not the selected configuration targetRevision. A failed or unknown result stays visible and cannot authorize a promotion.
- smoke refers to HTTP readiness for this feature. Workload is ready only after verified rollout and successful HTTP readiness for the same environment and digest. Synthetic learner E2E is the responsibility of [staging-evidence](../../staging-evidence/spec.md).
- A missing binding or unverifiable candidate before deployment records the reason as blocked without a write. If a request may have been accepted but evidence remains incomplete, report an unknown rollout and reconcile before retry.

Olympus validates the authenticated CI envelope against its [intake contract](../../staging-evidence/contracts/openapi.yaml), then creates a separate scoped projection. It retains producer identity and joins imageDigest and sourceSha to the exact producer workflow output. Main-driven, unknown or out-of-scope producer runs are not eligible. The producer publishes only to a dedicated candidate image repository. Staging and protected production may read the same approved digest; the producer cannot write a production registry location, change Git, dispatch a production workflow, or deploy a workload. No public evidence write endpoint is introduced here. Hosted secret sources and identities are referenced by handle. Secret values, Terraform state and unredacted command output are outside this contract.
