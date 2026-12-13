---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Specification — Provision a starter project

## 1. Context

The owner wants to create a new application with a short brief and environment choices. The existing project dialog previews simulated effects only. The first operational version previews a versioned starter and prepares the repository and desired-state change after explicit authorization.

[Roadmap step 7](../../roadmap.md#steps). [Existing demo plan and namespace selection](../../../src/ui/operations.jsx), [environment settings](../../../src/deployment/settings.jsx).

Owner means the managing user; Observer means a read-only user; Operator means the owner or an explicitly authorized operational role. Any write action in this first slice uses the existing Olympus administrator authorization.

## 2. Goals

- Show the complete execution plan before any external write.
- Resume a partially completed plan without duplicating repositories or desired-state proposals.
- Register the project and provide links to the starter and Helios proposal, and show verified first staging only after the delivery evidence pipeline confirms the actual digest.

## 3. Non-goals

- Opening a public repository is outside the pilot.
- Creating or reading secret values is outside the provisioner; references are reviewed separately.
- Merging Helios changes is handled by delivery and approval. Provisioning never deploys production. A selected staging target can be passed to the existing staging delivery feature after its gates succeed.

## 4. User stories

### US-01: Choose a supported private starter

**As a** Owner
**I want** to choose the approved starter
**So that** I can see the exact starter version that will create the project

### US-02: Review the intended resource names

**As a** Owner
**I want** to review project and environment names
**So that** my project does not collide with another workspace or cluster resource

### US-03: Inspect the planned external effects

**As a** Owner
**I want** to see the complete plan before execution
**So that** I can approve the exact resources that will be created

### US-04: Authorize a current provision plan

**As a** Observer
**I want** to see which actions are restricted
**So that** only the owner can authorize external project creation

### US-05: Recover a partially completed creation

**As a** Owner
**I want** to retry after an interrupted repository creation
**So that** Olympus avoids creating duplicates or adopting somebody else’s repository

### US-06: Open the Helios target proposal

**As a** Owner
**I want** to see the new project and its Helios proposal
**So that** I can review environment placement before any deploy

### US-07: Retry a recoverable plan from the portal

**As a** Owner
**I want** to see completed and blocked steps and retry unfinished work
**So that** I can recover the same plan safely

### US-08: Avoid accidental live actions during pilot setup

**As a** Owner
**I want** to test provisioning against local fixtures
**So that** I can tell which claims still require a live check

### US-09: Verify a starter on staging

**As a** Owner
**I want** to see when the starter has actually passed staging
**So that** I can open real release evidence from the project

## 5. Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an owner provides a valid brief and chooses the supported starter
**When** they generate a preview
**Then** Olympus identifies the starter version and intended private repository

### AC-02 (US-02) — error

**Given** a proposed repository or namespace collides with existing ownership
**When** the owner prepares the plan
**Then** Olympus identifies the conflict and leaves the existing resource untouched

### AC-03 (US-03) — cross-context

**Given** an owner has generated a plan with repository and cluster targets
**When** they inspect or refresh its preview
**Then** Olympus shows those proposed resources without creating anything outside Olympus

### AC-04 (US-04) — authorization

**Given** an observer attempts to confirm an owner-created plan
**When** the attempt reaches Olympus
**Then** Olympus denies the operation and nothing starts on their behalf

### AC-05 (US-05) — domain invariant

**Given** repository creation succeeded but the result was not saved before interruption
**When** the execution resumes
**Then** Olympus reconciles the already-owned repository and never creates a duplicate

### AC-06 (US-06) — cross-context

**Given** a private starter repository exists and the plan reaches placement
**When** the placement step completes
**Then** Olympus links one Helios proposal, shows the registered project as pending deployment and does not change any live target

### AC-07 (US-07) — happy path

**Given** a confirmed plan stops after completing an external step
**When** the owner inspects progress and retries
**Then** Olympus shows unchanged completed steps, the current blocker and a retry of only the remaining work

### AC-08 (US-08) — error

**Given** the live provider bindings are unavailable
**When** the owner exercises the same flow with synthetic provider responses
**Then** Olympus identifies simulation and records useful evidence without claiming live project creation

### AC-09 (US-09) — cross-context

**Given** a starter project has an applied Helios staging target, verified candidate digest and an approved, versioned project smoke profile
**When** the existing staging delivery evaluates the idempotently linked starter task and run
**Then** Olympus shows verified staging only for a matching canonical ready verdict with rollout, project smoke and complete observations; production is untouched

## 6. Non-functional requirements

| Aspect | Target | Verification |
|---|---|---|
| Consistency | Repeated equivalent delivery produces the same durable result under concurrent retries. | Verify replay and interruption at the service boundary. |
| Recoverability | Preserve last completed work and explicit missing evidence when a provider fails. | Inject failures before recording the provider result. |
| Observability | Distinguish success, conflict, unavailable dependency and blocked authorization. | Review structured audit evidence and sanitized failure tests. |
| Response time and load | No numeric production SLO adopted. | Measure a synthetic baseline before setting thresholds for live rollout. |

### Observable quality gates

- 1 external resource identity per approved per-plan operation across retries.
- 0 writes before confirmation or against an unapproved target.
- Preview lifetime and recovery deadline: platform owner confirms before enabling live provisioning.

## 6.1 Security / privacy

Owner actions are bound to authenticated role and workspace. Adapter access is scoped to the current approved resource. Persist references and verification facts rather than token payloads or raw response bodies. Provider data is untrusted input. Never execute commands in provider metadata or treat its text as instructions. A failed gate preserves previous confirmed state.

## 7. Metrics / KPIs

Record per-operation success, conflict and retry counts, age of unfinished steps, and the number of duplicate requests collapsed. Evaluate the first authorized fixtures before claiming live effectiveness.

## 8. Open questions

- Live provider identity and permissions are verified separately before enabling external actions. Local implementation uses isolated fixtures.
- Numeric performance targets belong to the readiness review after baseline measurement.
