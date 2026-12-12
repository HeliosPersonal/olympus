---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "L"
target_surfaces: ["backend-service", "web-frontend", "worker"]
---

# Architecture — Provision a starter project

## 1. Introduction and goals

The owner wants to create a new application with a short brief and environment choices. The existing project dialog previews simulated effects only. The first operational version previews a versioned starter and prepares the repository and desired-state change after explicit authorization. [Acceptance criteria](spec.md#5-acceptance-criteria).

## 2. Constraints

Owner-confirmed. Olympus manages the experience, Helios is the source of desired deployment state, and GitHub Actions applies it. Production remains a separately approved outcome. Environment inventory and an ordered deployment subset are project-level configuration.

Design choices. Reuse the existing React view and Node API, with server-owned transactional data and separately configured provider adapters. Write endpoints perform role and scope checks before effects. New records are additive. Preserve current local demo data and compatibility with workspace revision handling.

## 3. Context and scope

Olympus owns preview and execution state. An approved GitHub installation can create a private repository and propose a Helios change. Helios owns desired placement. Secret references are a recorded binding to separately authorized configuration.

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

Persist ProvisionPlan(workspaceId, planId, canonicalProjectSlug, templateVersion, normalized brief, selected environments, nonsecret references, expiry, fingerprint, status). StepAttempt(planId, stepKey, state, providerLocator, failureKind) keeps unique step identities. Store confirmed plan and audit together. Reserve same project slug per workspace before claiming any external resource; the configured organization and provider preflight recheck external uniqueness.

POST /api/projects/provisioning/preview accepts name, intent, starter ID and desired environment IDs. GET /api/projects/provisioning/:planId returns sanitized plan and step state. POST /api/projects/provisioning/:planId/confirm accepts the exact fingerprint and expected revision. POST /api/projects/provisioning/:planId/retry resumes a retryable confirmed execution. 403 denies non-admin or out-of-scope targets, 409 is stale/conflicting plan, 422 is invalid plan.

```mermaid
C4Container
System_Boundary(system, "Olympus") {
  Container(ui, "Olympus web UI", "React", "Shows plans, results and evidence")
  Container(server, "Olympus API", "Node", "Owns authorization and durable transitions")
  ContainerDb(db, "Local durable store", "SQLite", "Stores workspace-scoped records")
  Container(worker, "Provision worker", "Node", "Claims work and reconciles provider outcomes")
}
Rel(ui, server, "Requests and views authorized transitions")
Rel(server, db, "Persists state and audit")
Rel(worker, db, "Claims work and records step outcomes")
```

## 6. Runtime view

Admin chooses the approved starter and prepares a preview. Server computes names, refs, repository visibility and staged desired-state proposal without writing. Confirmation binds the exact fingerprint to a server execution. Worker reserves unique operations, reconciles existing outcomes after uncertainty, creates the private repo from the approved starter, records the commit, opens one Helios proposal, and registers the project as pending deployment. Updates use the existing project inventory contract. If staging is selected, the first rollout is a separate handoff to existing delivery and staging evidence after the Helios proposal is authorized and merge evidence is available.

If an identity or template is unavailable, the plan stays read-only. Timeout after side effect enters reconciliation; an unmatched existing repository is a conflict, not a resource to adopt or delete. A failed next step leaves completed resources visible and retries only unfinished steps. Manual cleanup requires a separate authorized operation.

```mermaid
sequenceDiagram
  actor Owner
  participant App as Web app
  participant Service as Olympus API
  participant Store as Durable store
  participant Provider as Configured provider
  participant Worker as Provision worker
  Owner->>App: Enter brief and environment choices
  App->>Service: Build and save read-only plan
  Service->>App: Return exact plan and fingerprint
  Owner->>App: Confirm live starter plan
  App->>Service: Claim the approved plan revision
  Service->>Store: Persist reservation, queued steps and audit
  Worker->>Store: Lease unfinished authorized work
  Worker->>Provider: Reconcile or perform approved private creation and proposal
  Worker->>Store: Persist locators, state and pending project registration
  App->>Service: Read current results and retry reason
  Worker->>Provider: Hand approved candidate to the existing staging lane
  Worker->>Store: Record staging only after matching verified delivery evidence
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

Provisioning passes selected environment inventory and separate secret references to project registration. It records sourceSha for delivery; a ReleaseTarget gets an imageDigest only once an artifact is actually available. If staging is configured, hand the approved starter candidate to the existing staging workflow once the Helios target and image digest are verified. The optional StageHandoff reserves one system-owned starter Task and Run for the workspace, plan and candidate digest before dispatch; link taskId, runId, targetRevision, smokeProfileId/revision, delivery request and canonical stagingEvidenceId. Reconcile by the same composite key before retries. Show staging complete only after matching canonical StagingEvidence is ready for that pinned project, digest, target/generation and smoke profile with complete observation. Production-only projects have no staging handoff and use their separate production policy and manual gate.

Planning contract. Use portable task cards and verify role-specific capability before dispatch. Cost and provider evidence remain linked to the owning operation.

## 9. Architecture decisions

| ADR | Status |
|---|---|
| [0001 — Use confirmed plans with durable idempotent steps](adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md) | Accepted |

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
