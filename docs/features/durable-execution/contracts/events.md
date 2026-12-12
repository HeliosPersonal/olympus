# Events — durable-execution

| Event | Producer | Consumers | Version 1 payload |
|---|---|---|---|
| run.queued | Authorized Start | Scheduler and run projection | runId, taskId, projectId, workflowRevision, baseSourceSha |
| attempt.finished | Fenced worker | Scheduler, finding service and projection | runId, stepId, attemptNo, lease identity, resultRef and usageRef |

Use durable event identity, recipient scope and an immutable evidence reference. Apply each event idempotently; if the same identity carries conflicting content, hold it for review. Retry with bounded backoff from the persisted cursor, then retain a redacted failure and reason in the audit/dead-letter record. Secrets and therefore plaintext credentials are outside the payload. Producer-specific trust and deduplication rules are in the SAD and test plan.
