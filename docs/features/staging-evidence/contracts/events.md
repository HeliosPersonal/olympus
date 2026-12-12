# Events — staging-evidence

| Event | Producer | Consumers | Version 1 payload |
|---|---|---|---|
| staging.verdict.recorded | Evidence evaluator | Run projection and production gate | stagingEvidenceId, runId, taskId, targetRevision, imageDigest, verdict, evidence refs |

Use durable event identity, recipient scope and an immutable evidence reference. Apply each event idempotently; if the same identity carries conflicting content, hold it for review. Retry with bounded backoff from the persisted cursor, then retain a redacted failure and reason in the audit/dead-letter record. Secrets and therefore plaintext credentials are outside the payload. Producer-specific trust and deduplication rules are in the SAD and test plan.
