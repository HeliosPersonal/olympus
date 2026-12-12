# Events — project-provisioning

| Event | Producer | Consumers | Version 1 payload |
|---|---|---|---|
| starter.staging.completed | Canonical staging evidence service | Provisioning state and owner UI | planId, taskId, runId, stagingEvidenceId, target and image digest, verdict |

Use durable event identity, recipient scope and an immutable evidence reference. Apply each event idempotently; if the same identity carries conflicting content, hold it for review. Retry with bounded backoff from the persisted cursor, then retain a redacted failure and reason in the audit/dead-letter record. Secrets and therefore plaintext credentials are outside the payload. Producer-specific trust and deduplication rules are in the SAD and test plan.
