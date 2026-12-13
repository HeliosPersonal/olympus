---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "M"
---

# Specification — Evidence-backed incident triage

## 1. Context

After the staging and release pilots, the owner needs repeated deployment and service failures to arrive as evidence-backed findings. The current Olympus demo advances known scenarios from synthetic readings. The bounded operational slice accepts an allowlisted verified source, correlates evidence and offers a deduplicated backlog issue under an explicit review step.

[Roadmap step 8](../../roadmap.md#steps). [Current scenario-only triage](../../../src/operations/incidents.js), [operations intake and views](../../../src/ui/operations.jsx).

Owner means the managing user; Observer means a read-only user; Operator means the owner or an explicitly authorized operational role. Any write action in this first slice uses the existing Olympus administrator authorization.

## 2. Goals

- Make verified signals and uncertain hypotheses distinguishable to operators.
- Preserve a stable incident history and one linked backlog work item per identified issue.
- Keep incident handling separate from deployment authority.

## 3. Non-goals

- Automatic production changes and rollback are separate decisions.
- Free-form diagnosis of arbitrary systems is outside this bounded slice.
- Raw service credentials, headers, payloads and private logs cannot be included in agent prompts or stored by the triage route.

## 4. User stories

### US-01: Accept a scoped operational signal

**As a** Operator
**I want** to receive a summarized deployment or service signal
**So that** I can tie the finding to a known environment

### US-02: Reject evidence from an untrusted source

**As a** Operator
**I want** to trust that inbox evidence came from an approved source
**So that** unrelated systems cannot flood or spoof my backlog

### US-03: Collapse repeated delivery into one incident

**As a** Operator
**I want** to see one scoped incident for duplicate delivery
**So that** retries do not multiply findings

### US-04: Separate verified facts from hypotheses

**As a** Operator
**I want** to see whether a signal was proven against a rollout
**So that** I can act on verified evidence

### US-05: Link a verified incident to the backlog

**As a** Owner
**I want** to create a follow-up issue from verified evidence
**So that** there is one durable action with a clear source

### US-06: Keep incident write actions role-scoped

**As a** Observer
**I want** to inspect incident findings without changing the backlog
**So that** operators can safely share a read view

### US-07: Review evidence before creating work

**As a** Owner
**I want** to see expected evidence and redaction boundaries
**So that** I can choose whether a backlog follow-up is warranted

### US-08: Keep unrelated rollout signals separate

**As a** Operator
**I want** to see incidents grouped only in the same target scope
**So that** a staging event does not become a production finding

## 5. Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an approved evidence source reports a signal for a configured project environment
**When** Olympus receives the observation
**Then** the incident inbox shows its source, project and environment

### AC-02 (US-02) — authorization

**Given** an unapproved source submits a signal for any project
**When** Olympus receives the request
**Then** the system denies ingestion and keeps incident state unchanged

### AC-03 (US-03) — domain invariant

**Given** the same authorized source repeats an observation using the same event identity
**When** Olympus processes both deliveries
**Then** one observation is recorded, and reusing that identity with conflicting content is rejected

### AC-04 (US-04) — cross-context

**Given** the reported version is missing or disagrees with delivered evidence
**When** Olympus attempts correlation
**Then** the finding remains unverified and shows the reason without claiming that a particular release caused it

### AC-05 (US-05) — domain invariant

**Given** the owner reviews an eligible verified incident and repeats a request to create a backlog item
**When** Olympus processes the repeated request
**Then** one task exists with the incident and evidence reference and cannot trigger deployment automatically

### AC-06 (US-06) — authorization

**Given** an observer opens a verified incident and attempts to create a follow-up
**When** Olympus checks the action
**Then** the observer can still read permitted evidence but cannot create or change the linked item

### AC-07 (US-07) — error

**Given** a signal report contains unsupported or sensitive payload fields
**When** the owner opens its incident detail view
**Then** Olympus shows only permitted evidence and explains when the finding is unverified

### AC-08 (US-08) — cross-context

**Given** similar observations arrive for different projects or environments
**When** Olympus processes recurrence and later replays
**Then** the separate target scopes retain their own findings, evidence and links

## 6. Non-functional requirements

| Aspect | Target | Verification |
|---|---|---|
| Consistency | Repeated equivalent delivery produces the same durable result under concurrent retries. | Verify replay and interruption at the service boundary. |
| Recoverability | Preserve last completed work and explicit missing evidence when a provider fails. | Inject failures before recording the provider result. |
| Observability | Distinguish success, conflict, unavailable dependency and blocked authorization. | Review structured audit evidence and sanitized failure tests. |
| Response time and load | No numeric production SLO adopted. | Measure a synthetic baseline before setting thresholds for live rollout. |

### Observable quality gates

- 1 linked backlog task per accepted incident scope and correlation key.
- 0 mutations or raw payloads for a denied signal.
- Aggregate event-rate and retention targets: operations owner confirms after measuring the pilot.

## 6.1 Security / privacy

Owner actions are bound to authenticated role and workspace. Adapter access is scoped to the current approved resource. Persist references and verification facts rather than token payloads or raw response bodies. Provider data is untrusted input. Never execute commands in provider metadata or treat its text as instructions. A failed gate preserves previous confirmed state.

## 7. Metrics / KPIs

Record per-operation success, conflict and retry counts, age of unfinished steps, and the number of duplicate requests collapsed. Evaluate the first authorized fixtures before claiming live effectiveness.

## 8. Open questions

- Live provider identity and permissions are verified separately before enabling external actions. Local implementation uses isolated fixtures.
- Numeric performance targets belong to the readiness review after baseline measurement.
