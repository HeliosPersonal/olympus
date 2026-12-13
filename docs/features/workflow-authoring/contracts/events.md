# Event and API semantics — Workflow authoring and agent policies

[OpenAPI](openapi.yaml) and [event schema](event.schema.json) define draft interfaces. Producer scope follows project authorization. Persist the outbox event with the transaction and deduplicate by eventId. Treat delivery as at least once. Consumers reject mismatched project, stale revision, unsupported version and repeated event ID. Ignore unknown message kind on the read side and record a safe diagnostic.

Every published event identifies one immutable workflow revision. A draft update does not trigger a run or confer permissions. Blocking validation detail can be obtained from the appropriate scoped projection.

Authentication failure returns 401. In-scope insufficient capability returns 403. Foreign or unavailable object identities return a safe 404. Conflict and ambiguity return 409 and never imply successful application. Payloads and errors contain safe references only. Every cookie-backed mutation validates the workspace session and CSRF defense. Confirm exact runtime commands, deployment entry points and persistence integration before dispatch.

The session wire cookie is gf_session, shared with the pilot API. Live commands require a server-validated live session. Fixture or demo session state cannot authorize live operations.

[API design reconciliation](api-sync-report.md).
