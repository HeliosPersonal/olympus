# API design reconciliation — environment-integrations

[OpenAPI](openapi.yaml) · [Specification](../spec.md) · [SAD](../sad.md) · [Data model](../data-model.md) · [Runtime flows](../sequences.md) · [Test plan](../test-plan.md)

| Operation | Contract ID | Declared statuses | Authority and command rules | Record/evidence ownership | AC |
|---|---|---|---|---|---|
| `GET /api/projects/{projectId}/environments` | `listEnvironments` | 200, 400, 401, 403, 404, 409, 422, 503 | Scoped project read | Stable environment ID and active target pointer | AC-01, AC-02, AC-04 |
| `PUT /api/projects/{projectId}/environments/{environmentId}` | `confirmEnvironmentBinding` | 200, 400, 401, 403, 404, 409, 422, 503 | Owner confirms exact current binding proposal against expected revision | Proposal, immutable revision, active binding, idempotency key and event | AC-01, AC-02 |
| `POST /api/projects/{projectId}/environments/{environmentId}/retire` | `retireEnvironment` | 200, 400, 401, 403, 404, 409, 422, 503 | Owner retires binding metadata once active references settle | Lifecycle, retained revision and binding request | AC-02 |
| `GET /api/projects/{projectId}/capabilities` | `listIntegrationCapabilities` | 200, 400, 401, 403, 404, 409, 422, 503 | Scoped redacted projection only | Configured grant, probe and current expiry | AC-03, AC-04 |
| `POST /api/projects/{projectId}/integration-probes` | `probeIntegrationCapability` | 200, 400, 401, 403, 404, 409, 422, 503 | Explicit read-only provider metadata scope | Authenticated provider receipt, freshness and safe reason | AC-03 |
| `POST /api/projects/{projectId}/integration-operations` | `requestIntegrationOperation` | 202, 400, 401, 403, 404, 409, 422, 503 | Owner or exact active workload identity and matching provider/action | Scoped grant and unique operation journal. Secret transfers use a separate channel. | AC-04, AC-05 |
| `GET /api/projects/{projectId}/integration-operations/{operationId}` | `getIntegrationOperation` | 200, 400, 401, 403, 404, 409, 422, 503 | Scoped redacted journal projection | Operation receipt with failure, pending and reconciliation states | AC-04, AC-05, AC-07 |
| `POST /api/projects/{projectId}/production-verification` | `evaluateProductionOnlyProof` | 200, 400, 401, 403, 404, 409, 422, 503 | Separate proof evaluator. This endpoint cannot authorize release. | Equivalent receipt and typed promotion handoff | AC-06 |
| `POST /api/projects/{projectId}/environment-binding-proposals` | `previewEnvironmentBinding` | 200, 400, 401, 403, 404, 409, 422, 503 | Owner read-only canonical target proposal | Expiring proposal before revision confirmation | AC-01, AC-02 |
| `POST /api/projects/{projectId}/integration-grants` | `issueScopedIntegrationGrant` | 200, 400, 401, 403, 404, 409, 422, 503 | Trusted grant authority may narrow existing provider and target scope | Grant revision, exact subject and allowed operation | AC-03, AC-04, AC-05 |
| `POST /api/projects/{projectId}/integration-grants/{grantId}/revoke` | `revokeScopedIntegrationGrant` | 200, 400, 401, 403, 404, 409, 422, 503 | Trusted grant authority atomically revokes before future provider dispatch | Grant revocation state and active attempt recheck | AC-03, AC-04, AC-05 |
| `POST /internal/projects/{projectId}/starter-integration-provision` | `reconcileStarterInfisical` | 200, 400, 401, 403, 404, 409, 422, 503 | Bound starter worker, separately approved environment/reference grant | Confirmed plan revision, resumable step and redacted partial result | AC-07 |

Scope is verified before every external operation. Cookie-authenticated commands retain the gf_session wire name, but the live workspace rejects demo sessions. Starter provisioning preconditions and the protected value channel stay distinct. The substitute proof endpoint supplies typed data to production promotion. Staging-backed approval retains its existing stagingEvidenceId. Keep authenticated values out of the admin API, journal, outbox, projection and model input.

This reconciliation covers the draft design. No live route, provider or integration behavior was verified. Application role checks, negative fixture tests, transport and rollout gates are verification prerequisites.
