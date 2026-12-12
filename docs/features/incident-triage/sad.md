---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "M"
target_surfaces: ["backend-service", "web-frontend"]
---

# Architecture — Evidence-backed incident triage

## 1. Introduction and goals

After the staging and release pilots, the owner needs repeated deployment and service failures to arrive as evidence-backed findings. The current Olympus demo advances known scenarios from synthetic readings. The bounded operational slice accepts an allowlisted verified source, correlates evidence and offers a deduplicated backlog issue under an explicit review step. [Acceptance criteria](spec.md#5-acceptance-criteria).

## 2. Constraints

Owner-confirmed. Olympus manages the experience, Helios is the source of desired deployment state, and GitHub Actions applies it. Production remains a separately approved outcome. Environment inventory and an ordered deployment subset are project-level configuration.

Design choices. Reuse the existing React view and Node API, with server-owned transactional data and separately configured provider adapters. Write endpoints perform role and scope checks before effects. New records are additive. Preserve current local demo data and compatibility with workspace revision handling.

## 3. Context and scope

Approved CI/telemetry evidence sources send summarized signals to Olympus. The operator validates findings in Olympus. Olympus appends a project backlog issue and audit evidence, leaving deployment actions in the authorized delivery lane.

```mermaid
C4Context
Person(owner, "Owner and observer", "Manages or views scoped projects")
System(olympus, "Olympus", "Handles authorized project operations")
System_Ext(provider, "Configured external providers", "Supply metadata or confirmed resource operations")
Rel(owner, olympus, "Views or confirms")
Rel(olympus, provider, "Uses configured scope")
```

## 4. Solution strategy

Reuse the existing SPA navigation, forms, and status tags. Server-side adapters keep external behavior behind a typed contract. Use an ephemeral local store and deterministic provider fixtures to test authorization, failure and retry.

## 5. Building block view

SignalReceipt(sourceId, eventId, payloadDigest) is unique per workspace and source event. Incident(workspaceId, projectId, environment, ruleId, normalizedFingerprint, observedDigest, firstSeen, lastSeen, sampleCount, evidenceRefs, state) has a unique scoped correlation key. Backlog link uses a deterministic sourceRef and an atomic one-issue transaction.

POST /api/operations/signals accepts authenticated sourceId, eventId, typed observable, occurredAt, projectId, environment and optional observedDigest. GET /api/projects/:projectId/incidents lists incident summaries with environment/status filters. POST /api/projects/:projectId/incidents/:id/link-task confirms the evidence-backed issue in the current revision. 403 denies unauthorized source/role, 409 reports conflicting event reuse or stale state, 422 reports invalid/unbound targets.

```mermaid
C4Container
System_Boundary(system, "Olympus") {
  Container(ui, "Olympus web UI", "React", "Shows plans, results and evidence")
  Container(server, "Olympus API", "Node", "Owns authorization and durable transitions")
  ContainerDb(db, "Local durable store", "SQLite", "Stores workspace-scoped records")
}
Rel(ui, server, "Requests and views authorized transitions")
Rel(server, db, "Persists state and audit")
```

## 6. Runtime view

Allowlisted source submits a typed signal. Service validates configured project/environment, permitted fields and timestamp, strips non-allowlisted data, and deduplicates event ID before evidence correlation. A verified corroborating observation updates incident evidence. The owner reviews the findings and chooses to link one task. Creation and link are one atomic operation. Incident restates deployment version only when a delivery record verifies it.

Unauthorized or unbound sources cannot create incidents. Conflicting reused event IDs are rejected; delayed events update time bounds without overwriting newer summaries. Unknown or invalid evidence remains unverified. If a link write fails, retry from confirmed state using the same sourceRef. No automatic production action is offered.

```mermaid
sequenceDiagram
  actor Owner
  participant App as Web app
  participant Service as Olympus API
  participant Store as Durable store
  participant Provider as Configured provider
  Provider->>Service: Deliver authenticated typed signal
  Service->>Store: Validate target and deduplicate receipt
  Service->>Store: Correlate with authoritative delivery evidence and commit sanitized rollup
  Owner->>App: Inspect incident evidence
  App->>Service: Read scoped summaries
  Service->>App: Show evidence and eligibility
  Owner->>App: Confirm eligible task link
  App->>Service: Submit incident ID and expected revision
  Service->>Store: Atomically create or return the single linked backlog task
  alt Authority or revision not verified
    Service-->>App: Display denial or re-review state without external effect
  else Transient provider or reconciliation block
    Service-->>App: Display scoped retryable or blocked state
  end
```

[Data model](data-model.md) · [OpenAPI contract](contracts/openapi.yaml) · [Screens](screens.md).

## 7. Deployment view

Start with local mock/fixture bindings, no live write capability. Enable approved installation credentials via deployment configuration of the server only after validating their operation and project scope. Record only nonsecret evidence. Rollback disables the route or adapter while preserving audit and durable operation state. Never compensate for an uncertain external result by deleting a resource.

## 8. Crosscutting concepts

Signal and incident records contain projectId, environment and optional observedDigest. DeliveryEvidence supplies reference and observed digest when available. Create a server-owned backlog task with stable sourceRef and audit event inside the same transaction. The new backlog item starts no execution.

Planning contract. Use portable task cards and verify role-specific capability before dispatch. Cost and provider evidence remain linked to the owning operation.

## 9. Architecture decisions

| ADR | Status |
|---|---|
| [0001 — Verify signal provenance and deduplicate by stable project-scoped identity](adr/0001-verify-signal-provenance-and-deduplicate-by-stable-project-scoped-identity.md) | Accepted |

## 10. Quality requirements

Acceptance tests exercise real local persistence, authorization checks and negative paths. Cross-context calls use dedicated contract fixtures. Notify the user about blocked or retryable operations through a scoped status view.

## 11. Risks and technical debt

| Risk | Mitigation | Owner and gate |
|---|---|---|
| Live provider behavior differs from fixture | Validate the approved metadata or sandbox operation separately and fail closed on uncertainties. | Operator before enabling a live adapter |
| Source content includes irrelevant or sensitive text | Parse bounded structured fields and only retain evidence pointers and summaries. | Implementer before enabling provider intake |
| A retry repeats an external action | Durable identity and safe reconciliation before retry. | Implementer before exposing retry |
| A pre-existing workspace update overwrites new state | Server-owned writes, revision checks and reconnect/restart tests. | Implementer before enabling the new path |

## 12. Glossary

Workspace scope is assigned by the authenticated Olympus session or configured source. A target is a project and environment binding plus verified artifact information when relevant. Evidence is verified through an authoritative source before its status can justify follow-up.
