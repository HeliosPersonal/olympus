# Helios staging delivery contract

| Input | Authority | Validation |
|---|---|---|
| projectId, environment, namespace, targetRevision | Helios Git record at desiredCommit | Required. Environment must be staging for the pilot and must match the configured namespace and credential references. |
| sourceSha, imageDigest, producerWorkflowRunId | Constant Learning CI | Immutable SHA and sha256 digest. Verify from the successful producer run. |
| runId, workflowRevision | Olympus | Optional for the isolated integration pilot; required to correlate an Olympus task. |
| operationKey | Helios workflow / dispatch adapter | Use project, environment and immutable desiredCommit. Review existing outcome before replay. |

The originating workflow emits one redacted record with projectId, environment, desiredCommit, workflowRunId (rollout), producerWorkflowRunId (build), sourceSha, imageDigest, targetRevision, observedDigest, rollout, smoke and timestamps. The record carries runId and workflowRevision when available. Olympus verifies the authenticated CI and observed target identity before declaring staging verified.

- rollout.status is verified, failed or unknown. Verified rollout requires observedDigest to equal imageDigest. Failed or unknown rollout may carry an observedDigest, or omit it or report null. A failed or unknown result stays visible and cannot authorize a promotion.
- smoke refers to HTTP readiness for this feature. Workload is ready only after verified rollout and successful HTTP readiness for the same environment and digest. Synthetic learner E2E is the responsibility of [staging-evidence](../../staging-evidence/spec.md).
- A missing binding or unverifiable candidate before deployment records the reason as blocked without a write. If a request may have been accepted but evidence remains incomplete, report an unknown rollout and reconcile before retry.

No web API is introduced here. Hosted secret sources and identities are referenced by handle. Secret values, Terraform state and unredacted command output are outside this contract.
