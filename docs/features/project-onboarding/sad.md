---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "M"
target_surfaces: ["backend-service", "web-frontend"]
---

# Architecture — Existing repository onboarding

## 1. Introduction and goals

The owner needs to register Constant Learning without changing its existing delivery workflow. The first release imports one whole repository per project. The current Olympus project entries are demo records. Registration discovers read-only evidence, lets the owner correct environment bindings and then records the accepted inventory. [Acceptance criteria](spec.md#5-acceptance-criteria).

## 2. Constraints

Owner-confirmed. Olympus manages the experience, Helios is the source of desired deployment state, and GitHub Actions applies it. Production remains a separately approved outcome. Environment inventory and an ordered deployment subset are project-level configuration.

Design choices. Reuse the existing React view and Node API, with server-owned transactional data and separately configured provider adapters. Write endpoints perform role and scope checks before effects. New records are additive. Preserve current local demo data and compatibility with workspace revision handling.

## 3. Context and scope

An allowlisted GitHub installation, authenticated Olympus admins/observers and the project catalog are in scope. GitHub is a metadata provider. Helios supplies desired bindings.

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

Persist a preview keyed by workspace and preview ID, with canonical provider repository ID, canonical baseRef, pinned discovery SHA, normalized evidence, base project revision and expiry. Enforce one active registered project per workspace and provider repository ID. Reuse the existing project ID and pipeline selection on rescan. Existing simulated entries can be attached only through an explicit owner selection.

POST /api/projects/onboarding/preview accepts a structured GitHub owner/repository identifier and optional branch ref. An omitted ref selects the current provider default at preview and is normalized to refs/heads/<branch>. GET /api/projects/onboarding/:previewId reads the owner-visible preview. POST /api/projects/onboarding/:previewId/confirm accepts expectedRevision, environment bindings and an optional existing projectId. 403 denies observer mutation, 409 reports duplicate or stale revisions, 422 reports missing/invalid evidence or mismatched bindings. Return sanitized messages and never echo provider credentials.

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

An admin requests a preview and the service pins the commit SHA. Metadata discovery records relative source paths and candidate targets. The owner resolves the environment mapping for a whole repository, previews any conflicts and confirms. Confirmation persists baseRef from the preview and discoverySha from inventory. Starting a run resolves baseRef afresh to baseSourceSha. If a branch is deleted or renamed, block starting a new run until the owner confirms a new binding. Do not silently fall back to another branch or discoverySha. Confirm locks the current workspace revision, creates or attaches the project and appends the audit event in one transition. Rescan repeats discovery without replacing confirmed mappings until confirmation.

Unavailable metadata yields a retryable preview error. Unknown deployment/secret bindings stay unknown. A duplicate confirm returns the existing result; a conflicting or stale request returns a refreshed review requirement. Do not execute repository content.

```mermaid
sequenceDiagram
  actor Owner
  participant App as Web app
  participant Service as Olympus API
  participant Store as Durable store
  participant Provider as Configured provider
  Owner->>App: Open import and select repository
  App->>Service: Request read-only preview
  Service->>Provider: Resolve authoritative repository ID and tracked revision
  Provider->>Service: Return scoped metadata
  Service->>App: Return immutable review or retryable status
  Owner->>App: Review bindings and confirm
  App->>Service: Confirm preview against workspace version
  Service->>Store: Atomically register once and audit
  Service->>App: Show registered project or review conflict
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

The resulting inventory carries projectId, provider repository ID, baseRef, discoverySha, relative evidence paths, ordered deployment targets, and separate nullable Infisical references. A ReleaseTarget is resolved later by adding a verified imageDigest to the selected environment; onboarding cannot fabricate one. A run independently resolves and pins a fresh baseSourceSha at intake. A moved default branch must never cause execution to use the stale discoverySha as its source.

Planning contract. Use portable task cards and verify role-specific capability before dispatch. Cost and provider evidence remain linked to the owning operation.

## 9. Architecture decisions

| ADR | Status |
|---|---|
| [0001 — Use read-only review before local registration](adr/0001-use-read-only-review-before-local-registration.md) | Accepted |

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
