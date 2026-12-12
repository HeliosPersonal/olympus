# API design reconciliation — production-promotion

[OpenAPI](openapi.yaml) · [Specification](../spec.md) · [Runtime design](../sad.md) · [Test plan](../test-plan.md)

| Operation | Contract ID | Declared statuses | Upstream source |
|---|---|---|---|
| `POST /api/runs/{runId}/production-decisions` | `recordProductionDecision` | 201, 200, 401, 403, 404, 409, 422 | Package runtime and acceptance sections |
| `POST /internal/delivery/promotions/{promotionId}/claim` | `claimProductionDispatch` | 201, 200, 401, 403, 404, 409, 422 | Package runtime and acceptance sections |

Contract decisions are checked against the package's domain state and the [cross-feature runtime mapping](../../../feature-flow-coverage.md). Follow the scoped error and retry branch in the sequence before adding a new response. Records carry redacted IDs and evidence pointers only. Authority, revision preconditions and idempotent retry are server-side. The HTTP projection is a different boundary from trusted CI, approval or telemetry intake.

This review covers the design artifacts. Route-to-code parity, real provider responses, exact live permissions, and behavior at measured scale remain implementation and deployment checks. When a contract changes, confirm its acceptance mapping, upstream field origins and negative branches before moving the affected task to implementation.
