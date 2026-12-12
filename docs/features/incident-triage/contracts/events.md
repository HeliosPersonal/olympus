# Events — incident-triage

| Event | Producer | Consumers | Version 1 payload |
|---|---|---|---|
| signal.accepted | Authorized telemetry source through ingestion | Incident correlator and audit | workspaceId, sourceId, eventId, projectId, environment, service, occurredAt, fingerprint, evidenceRef, optional observedDigest |
| incident.task.linked | Transactional incident service | Backlog and audit | incidentId, taskId, projectId and sourceRef |

Use durable event identity, recipient scope and an immutable evidence reference. Apply each event idempotently; if the same identity carries conflicting content, hold it for review. Retry with bounded backoff from the persisted cursor, then retain a redacted failure and reason in the audit/dead-letter record. Secrets and therefore plaintext credentials are outside the payload. Producer-specific trust and deduplication rules are in the SAD and test plan.
