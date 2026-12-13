# API design reconciliation — Task workspace

| Interface | Contract and state | Verification |
|---|---|---|
| List, create and edit | Each request resolves the active workspace and project and scopes results. Draft edits increment a task revision. Commands compare expected revision and current permission. | TW-T01 and TW-T02 cover scoped projects, all intake modes, drafts and queue commands. |
| Canonical Start | The [durable execution API](../../durable-execution/contracts/openapi.yaml) owns Start. The workspace supplies expected task and workflow revisions plus idempotency key and anti-CSRF token. | TW-T03 and TW-T04 cover concurrent edits and preserve one pinned run on repeat. |
| Evidence and deep links | Resolve each parent and link at current scope. Do not copy readiness, approval or usage evidence from rehearsal into live authority. | TW-T05 and TW-T06 cover unavailable links, preserved history and rehearsal separation. |

[OpenAPI](openapi.yaml), [events](events.md), [data model](../data-model.md), [test plan](../test-plan.md). This reconciliation covers design. Real route parity and authorization probes require implementation.
