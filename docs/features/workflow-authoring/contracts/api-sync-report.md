# API design reconciliation — workflow-authoring

[OpenAPI](openapi.yaml) · [Specification](../spec.md) · [SAD](../sad.md) · [Data model](../data-model.md) · [Runtime flows](../sequences.md) · [Test plan](../test-plan.md)

| Operation | Contract ID | Declared statuses | Authority and command rules | Record/evidence ownership | AC |
|---|---|---|---|---|---|
| `GET /api/projects/{projectId}/workflows/{workflowId}/draft` | `getWorkflowDraft` | 200, 400, 401, 403, 404, 409, 422, 503 | Observer/owner scoped read, historical authorization | Draft and active workflow identity | AC-01, AC-06 |
| `PUT /api/projects/{projectId}/workflows/{workflowId}/draft` | `saveWorkflowDraft` | 200, 400, 401, 403, 404, 409, 422, 503 | Owner mutation, current draft revision | Draft plus single workflow audit event | AC-01, AC-02, AC-06 |
| `POST /api/projects/{projectId}/workflows/{workflowId}/validate` | `validateWorkflowDraft` | 200, 400, 401, 403, 404, 409, 422, 503 | Owner draft validation, sorted typed issues and blocked release eligibility | Read-only graph, model-role rules and verified W04 policy | AC-02, AC-03, AC-04, AC-06 |
| `POST /api/projects/{projectId}/workflows/{workflowId}/publish` | `publishWorkflowRevision` | 200, 400, 401, 403, 404, 409, 422, 503 | Owner compare-and-swap and idempotent scoped publication | Immutable revision, activation pointer, and redacted event. Release-blocked publication is allowed without substitute policy. | AC-03, AC-04, AC-05, AC-06 |
| `GET /api/projects/{projectId}/workflows/{workflowId}/revisions/{revision}` | `getWorkflowRevision` | 200, 400, 401, 403, 404, 409, 422, 503 | Observer/owner scoped read of a pinned revision | Immutable revision and distinct task run association | AC-05, AC-06 |

The published snapshot stores normalized graph and layout, verified target binding revisions, model policy and release eligibility. Durable starts read a pinned version. The UI controls publication, not promotion. W04 policy evidence and production approval are rechecked at the trusted boundaries. A blocked production-only publication never authorizes production.

This reconciliation covers the draft design. No live route, provider or integration behavior was verified. Application role checks, negative fixture tests, transport and rollout gates are verification prerequisites.
