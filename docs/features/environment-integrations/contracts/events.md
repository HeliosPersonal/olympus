# Event and API semantics — Environment and integration administration

[OpenAPI](openapi.yaml) and [event schema](event.schema.json) define draft interfaces. Producer scope follows project authorization. Persist the outbox event with the transaction and deduplicate by eventId. Treat delivery as at least once. Consumers reject mismatched project, stale revision, unsupported version and repeated event ID. Ignore unknown message kind on the read side and record a safe diagnostic.

Probe events describe exact read-only capability and freshness rather than grants. Provider outcome and secret value both stay out of broadcast payloads. Operation receipt references cannot be used as credentials.

Authentication failure returns 401. In-scope insufficient capability returns 403. Foreign or unavailable object identities return a safe 404. Conflict and ambiguity return 409 and never imply successful application. Payloads and errors contain safe references only. Every cookie-backed mutation validates the workspace session and CSRF defense. Confirm exact runtime commands, deployment entry points and persistence integration before dispatch.

The session wire cookie is gf_session, shared with the pilot API. Live commands require a server-validated live session. Fixture or demo session state cannot authorize live operations.

[API design reconciliation](api-sync-report.md).
