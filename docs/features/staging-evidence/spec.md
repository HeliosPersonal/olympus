---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Spec — staging-evidence

## 1. Context

Olympus should expose a dependable staging verdict for a real Constant Learning task. The Environments view can list project targets, but release artifacts, simulated observations and CI workflow outcomes are not linked to an immutable staging candidate. [Idea brief](../../idea-brief.md) · [Roadmap](../../roadmap.md)

## 2. Goals

- Trace an approved staging workflow dispatch to exact commit and image digests, Kubernetes observed runtime and synthetic smoke evidence.
- Observe staging for a configured interval, preserve interrupted samples and stop production handoff on a failed or unverified candidate.
- Open a single task view that shows attributable verification failures, rework and cost evidence.

## 3. Non-goals

- Production promotion writes, arbitrary environment provisioning and real production data are handled separately.
- Automated access to new secret bindings and arbitrary target selection are outside this feature.

## 4. User stories

### US-01: Pin a staging candidate

**As a** Owner
**I want** to tie a task to one verified target and artifact
**So that** I can tell which change was tested

### US-02: Reconcile an interrupted delivery

**As a** Release operator
**I want** to recover after duplicate or lost CI signals
**So that** I can avoid starting a second delivery

### US-03: Verify the learner journey

**As a** QA operator
**I want** to review assertions from an isolated testing identity
**So that** I can trust that evidence belongs to the pinned rollout

### US-04: Require complete health evidence

**As a** Owner
**I want** to see an explicit verdict and the reasons that block it
**So that** I can make a release decision from evidence

### US-05: Inspect scoped staging evidence

**As a** Observer
**I want** to open redacted verification reports within my project
**So that** I can understand the outcome without seeing secrets

## 5. Acceptance criteria

### AC-01 (US-01) — happy path

**Given** an eligible run and target snapshot
**When** the staging intent is recorded twice for the same operation key
**Then** it references one candidate and retains the original target revision, source SHA and digest.

### AC-02 (US-01) — authorization

**Given** an authenticated CI envelope with missing provenance, or evidence for another project, environment, desired commit or workflow run
**When** Olympus processes it
**Then** intake rejects it without advancing the task; a scoped UI projection cannot be used as intake.

### AC-03 (US-02) — cross-context

**Given** a dispatch event is replayed or its response is lost
**When** Olympus reconciles the recorded operation
**Then** it reuses the known workflow run and does not assume completion from a callback alone.

### AC-04 (US-02) — domain invariant

**Given** CI succeeds but the observed deployment digest differs or is missing
**When** rollout evidence is evaluated
**Then** staging is not ready and the mismatch or missing observation is recorded.

### AC-05 (US-03) — happy path

**Given** a versioned project smoke profile, isolated test identity and matching deployment
**When** the synthetic fixture executes the configured scenario
**Then** profile, digest, generation and per-step assertions are retained through a redacted reference; missing or changed bindings block the smoke result.

### AC-06 (US-04) — error

**Given** a policy defines a time window and required signals for a pinned digest and target generation
**When** collection resumes after restart, receives duplicates or observes a replacement during the window
**Then** coverage counts only unique timestamped samples for the pinned digest and generation; missing coverage remains unknown, and takeover invalidates the window.

### AC-07 (US-04) — domain invariant

**Given** rollout and smoke pass for the pinned digest
**When** the observation window closes
**Then** ready requires complete healthy evidence for the unchanged candidate, smoke profile and generation; failure, missing coverage or takeover appends a linked finding and denies promotion.

### AC-08 (US-05) — authorization

**Given** stored staging evidence
**When** a permitted user reads through the run endpoint
**Then** it returns the exact evidence and its findings; an unrelated identity cannot read them and a non-ready verdict has no promotion reference.

### AC-09 (US-05) — happy path

**Given** a verified, blocked or inconclusive staging run
**When** the owner opens its task
**Then** the view shows digest, target, workflow run, rollout, smoke, window, cost and reasons with redacted drill-down links.

### AC-10 (US-03) — cross-context

**Given** a local fixture and a separately enabled live staging integration
**When** the gate runs
**Then** fake end-to-end cases always execute and a live pass requires verified staging bindings; missing live access is reported explicitly.

## 6. Non-functional requirements

- A missing or stale report cannot become a pass. Evidence must retain source timestamps, immutable identifiers and correlation keys.
- A monitoring gap fails closed according to the verified policy. Use injected clocks and a bounded poll interval. Record absent external systems as unknown.
- Derive staging-ready only from verified rollout, smoke and a full observation window; persist each decision and permit independent audit.

### Observable quality gates

- 0 ready verdicts for incomplete observations, missing provenance or generation takeover.
- 1 pinned candidate identity per verified evidence record.
- Smoke timeout, observation duration and healthy thresholds: delivery owner confirms before the first live staging verification.

## 6.1 Security / privacy

Data classification is confidential for execution metadata. Synthetic test users are used in live smoke checks. Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly. Independent security review is required before live permissions are enabled.

## 7. Metrics / KPIs

Record dispatch to rollout, smoke duration, observation coverage, fault counts and verified candidate decisions. Display measured worker time and spend from the linked Olympus run.

## 8. Open questions

Before a live run, verify the project-specific staging binding, isolated test bot and database, smoke URL or internal endpoint, and an agreed health policy. A fixture-backed policy with deterministic sample counts completes local readiness without assuming production values. Owners are the delivery lead and relevant access owner. Final SLOs may be refined from the pilot measurements.
