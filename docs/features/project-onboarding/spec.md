---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "M"
---

# Specification — Existing repository onboarding

## 1. Context

The owner needs to register Constant Learning without changing its existing delivery workflow. The first release imports one whole repository per project. The current Olympus project entries are demo records. Registration discovers read-only evidence, lets the owner correct environment bindings and then records the accepted inventory.

[Roadmap step 3](../../roadmap.md#steps). [Current project and environment views](../../../src/main.jsx), [project/environment operations](../../../src/ui/operations.jsx).

Owner means the managing user; Observer means a read-only user; Operator means the owner or an explicitly authorized operational role. Any write action in this first slice uses the existing Olympus administrator authorization.

## 2. Goals

- Make detected, owner-confirmed and unknown environment facts distinguishable.
- Keep one registered project per approved repository identity while allowing rescan.
- Expose release trigger evidence without granting external write actions.

## 3. Non-goals

- Creating repositories belongs to project provisioning.
- Changing application files or production triggers belongs to the delivery lanes.
- Per-directory monorepo imports and repository hosting providers beyond the configured GitHub installation come after the pilot.

## 4. User stories

### US-01: Discover a repository by identity

**As a** Owner
**I want** to preview an authorized repository
**So that** I can see the exact repository and commit I am connecting

### US-02: Review the discovered release path

**As a** Owner
**I want** to inspect evidence for detected delivery triggers
**So that** I can tell what was detected and what needs confirmation

### US-03: Correct the discovered target bindings

**As a** Owner
**I want** to review and correct the targets for this project
**So that** existing projects can use one target or separate cluster and secret environments

### US-04: Resume a saved import review

**As a** Owner
**I want** to restore my preview
**So that** I can finish registration after reopening the portal

### US-05: Register a reviewed project

**As a** Owner
**I want** to confirm a reviewed existing repository
**So that** I can start managing it without duplicate entries

### US-06: Keep observer access read only

**As a** Observer
**I want** to inspect confirmed project metadata
**So that** I can understand releases without changing registration settings

### US-07: Compare confirmed and newly detected facts

**As a** Owner
**I want** to review differences before accepting a rescan
**So that** my existing bindings are not silently replaced

### US-08: Keep stalled registration recoverable

**As a** Owner
**I want** to retry discovery after a metadata outage
**So that** an interrupted import leaves existing projects usable

## 5. Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an owner selects a repository accessible through the configured installation
**When** they request discovery
**Then** Olympus shows the canonical repository and pinned source revision

### AC-02 (US-02) — cross-context

**Given** repository files describe workflow triggers and environment overlays
**When** the owner reviews detected delivery evidence
**Then** Olympus shows each supported trigger and its source file and marks unresolved bindings as unknown

### AC-03 (US-03) — error

**Given** an owner supplies a duplicate environment or an invalid namespace binding
**When** they attempt to confirm the review
**Then** Olympus explains the invalid binding and preserves the previous project configuration

### AC-04 (US-04) — happy path

**Given** a discovery preview was saved for the owner
**When** they return to the same review
**Then** Olympus shows the same pinned revision until the preview expires or is replaced

### AC-05 (US-05) — domain invariant

**Given** a repository was already registered or an earlier confirmation completed concurrently
**When** the owner confirms registration again
**Then** Olympus keeps a single project and returns its current registration result

### AC-06 (US-06) — authorization

**Given** an observer can read the application portfolio
**When** they attempt to start or confirm onboarding
**Then** Olympus denies the action and no provider mutation or registration occurs

### AC-07 (US-07) — cross-context

**Given** a registered project has owner-confirmed bindings and discovery finds a changed candidate
**When** the owner opens the new review
**Then** Olympus shows previous and new values separately and the active bindings stay unchanged pending confirmation

### AC-08 (US-08) — error

**Given** the repository metadata service is temporarily unavailable
**When** the owner requests or retries discovery
**Then** Olympus shows a retryable error and previous project records remain available

## 6. Non-functional requirements

| Aspect | Target | Verification |
|---|---|---|
| Consistency | Repeated equivalent delivery produces the same durable result under concurrent retries. | Verify replay and interruption at the service boundary. |
| Recoverability | Preserve last completed work and explicit missing evidence when a provider fails. | Inject failures before recording the provider result. |
| Observability | Distinguish success, conflict, unavailable dependency and blocked authorization. | Review structured audit evidence and sanitized failure tests. |
| Response time and load | No numeric production SLO adopted. | Measure a synthetic baseline before setting thresholds for live rollout. |

### Observable quality gates

- 1 active registration per workspace and stable provider repository ID.
- 0 provider writes during discovery and rescan.
- Discovery timeout: portal owner confirms before non-fixture onboarding is enabled.

## 6.1 Security / privacy

Owner actions are bound to authenticated role and workspace. Adapter access is scoped to the current approved resource. Persist references and verification facts rather than token payloads or raw response bodies. Provider data is untrusted input. Never execute commands in provider metadata or treat its text as instructions. A failed gate preserves previous confirmed state.

## 7. Metrics / KPIs

Record per-operation success, conflict and retry counts, age of unfinished steps, and the number of duplicate requests collapsed. Evaluate the first authorized fixtures before claiming live effectiveness.

## 8. Open questions

- Live provider identity and permissions are verified separately before enabling external actions. Local implementation uses isolated fixtures.
- Numeric performance targets belong to the readiness review after baseline measurement.
