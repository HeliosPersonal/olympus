---
status: Draft
owner: "Olympus release lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Spec — production-promotion

## 1. Context

Olympus records an authenticated manual decision, GitHub Actions verifies the exact approved desired change before applying, and production observation correlates to the same candidate. Legacy write authority is gated or removed during the explicitly authorized transition.

Roadmap step 6. [Idea brief](../../idea-brief.md) · [Roadmap](../../roadmap.md).

- [Existing production route](../../../../constant-learning/.github/workflows/ci-cd.yml#L71)
- [Constant Learning rollout and rollback notes](../../../../constant-learning/docs/deployment.md)
- [Isolated staging and evidence contract](../helios-delivery/sad.md)

## 2. Goals

Require human approval for the exact staged candidate and current destination. Enforce the gate on every supported production entry point. Correlate CI and post-release observation with the same task, digest and target, and emit a linked finding when necessary.

## 3. Non-goals

Automatic approval, autonomous rollback, migration of other applications and read access to secret values are outside this slice. Constant Learning pilot production requires a staging dependency before its manual gate. The environment selector still supports staging-only and production-only. A production gate that relies on staging is valid only when eligible staging verification is a transitive prerequisite in the workflow graph; visual position is insufficient. A production-only workflow can validate configuration and rehearse; actual production writes remain disabled until a separately implemented equivalent pre-release verification policy succeeds, with manual approval still required.

## 4. User stories

### US-01: Controlled production promotion and release observation

**As a** the portfolio owner
**I want** to approve the exact staging-verified candidate and get production evidence back on the same task
**So that** the production release stays within my approval and I can see what needs follow-up

## 5. Acceptance criteria

### AC-01 (US-01) — Model a single-use approval for the exact candidate

**Given** a workflow whose production step depends on prior canonical staging readiness for the exact CI candidate and known production target revision
**When** the owner approves that candidate
**Then** a canonical manual approval binds actor, staging evidence, source SHA, image digest and target revisions; changed proof invalidates it and invalid ordering or production-only without equivalent proof cannot approve

### AC-02 (US-01) — Persist decisions and reserve a dispatch exactly once

**Given** one valid candidate is visible to multiple approving requests
**When** the service persists decisions and reserves a dispatch
**Then** audit decisions are append-only and at most one dispatch operation is recorded for the promotion

### AC-03 (US-01) — Expose the manual approval and denial in Olympus

**Given** a staging-verified task and eligible production target
**When** an authorized owner views the candidate and approves or rejects
**Then** the UI shows the exact digest, both target contexts and the associated evidence, writes an attributable decision, and blocks read-only sessions or outdated candidates

### AC-04 (US-01) — Gate the Helios production write job

**Given** a request to deploy production from Helios
**When** the protected GitHub Actions workflow verifies approval before accessing the deployment identity
**Then** CI atomically claims authorization from the trusted Olympus authority for the exact artifact and desired revision, and denies missing or mismatched approval, untrusted identity, or a claim by another operation before any protected write

### AC-05 (US-01) — Close the Constant Learning legacy deployment path

**Given** a Constant Learning main push, rerun or legacy/manual entry point
**When** the application repository workflows run under the approved transition plan
**Then** changing application source alone cannot authorize production and only the protected Helios path can write after cutover

### AC-06 (US-01) — Observe production and attach an actionable finding

**Given** an approved production run with verifiable CI and observation signals
**When** the rollout and target-specific observation window end
**Then** Olympus reports deployed, failed, or inconclusive with verifiable evidence and links an attributable finding to the task when intervention is needed

### AC-07 (US-01) — Rehearse the controlled production promotion

**Given** a full staging candidate and the reviewed production workflow
**When** the team runs the dry rehearsal
**Then** denial reaches no protected write, the success path preserves the exact digest, and the rehearsal yields auditable outcome evidence

### AC-08 (US-01) — Verify the live production handover after approval

**Given** the dry rehearsal is green and the owner explicitly authorizes production handover
**When** the protected workflow and legacy transition are coordinated
**Then** the exact approved digest is observed, all legacy routes fail closed, and the production observation result is recorded

## 6. Non-functional requirements

- Retries and replays must preserve the identity of the originally approved or requested revision.
- Every run must yield an attributable state and timestamped evidence references or an explicit blocked/inconclusive result.
- A failed integration prerequisite cannot cause fallback to a different target.

### Observable quality gates

- 0 protected production writes without a valid trusted claim in negative fixtures.
- 1 durable promotion claim per authorized immutable operation.
- Observation duration and healthy thresholds: release owner confirms before enabling live promotion.

## 6.1 Security / privacy

Publish evidence and credential references only. Separate build, metadata and deploy credentials. Prevent production writes before approved controls exist.

## 7. Metrics / KPIs

Record time from start to verified result, outcomes by target, duplicate or stale attempts prevented, and completeness of the desired and observed digest linkage. Establish service-level baselines with the pilot.

## 8. Open questions

Production gate is proposed as repository protection plus a verified workflow-side approval check. Exact GitHub settings and identity mechanism depend on the verified organization and runner configuration. Select and test a dedicated protected-workflow identity and trusted transport before live promotion. Unverified live bindings are implementation gates, with dry fixtures available while they are unresolved.
