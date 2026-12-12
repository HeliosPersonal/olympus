---
id: "T9"
title: "Hand off the first approved staging rollout"
layer: "app"
deps: ["T6", "T8"]
blocks: []
acs: ["AC-09"]
files_hint: ["project-provisioning/staging-handoff.js", "test/provisioning-staging-handoff.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T9 — Hand off the first approved staging rollout

## Place in the sequence

Wave 8. Requires T6 (Propose Helios placement and register), T8 (Exercise an authorized dry run end to end). Blocks None.

## Why (user story)

### US-09: Verify a starter on staging

**As a** Owner
**I want** to see when the starter has actually passed staging
**So that** I can open real release evidence from the project

spec.md §4, US-09, verbatim — [story](../spec.md#us-09-verify-a-starter-on-staging).

## Inlined context

Reuse ReleaseTarget and DeliveryEvidence interfaces from the Helios delivery and staging evidence features. Atomically reserve one system-owned starter Task and Run per workspace, plan and candidate digest; preserve identity on retries. Bind the approved project smoke profile and target revision. Missing target, pending Helios proposal, uncertain digest, changed profile or generation, failed smoke, incomplete observation or a production-only plan never reports verified staging. This task depends externally on shipped staging-evidence and approved Helios staging adapter.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T9, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

See `provision_plans`, `provision_steps`, `provisioning_stage_handoffs` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Persist planId, candidateDigest, taskId, runId, targetRevision, smokeProfileId and smokeProfileRevision, deliveryRequestId, stagingEvidenceId and status as an additive plan relation; production stays outside the handoff.

sad.md §5, T9, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T9, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-09 (US-09) — cross-context

**Given** a starter project has an applied Helios staging target, verified candidate digest and an approved, versioned project smoke profile
**When** the existing staging delivery evaluates the idempotently linked starter task and run
**Then** Olympus shows verified staging only for a matching canonical ready verdict with rollout, project smoke and complete observations; production is untouched

spec.md §5, AC-09, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- [ ] Bind the approved project smoke profile and reject E2E-only or incomplete-window success. Replay and concurrent handoff use the same task and run IDs.
- [ ] Read the live repository and confirm the indicated insertion points.
- [ ] Add the named failure or acceptance test first.
- [ ] Implement the smallest bounded change. Reuse existing roles, data and UI primitives.
- [ ] Run the build and relevant suite and capture actual output.

## Edge cases

| Case | Expected behavior |
|---|---|
| Evidence is insufficient or provider is unavailable | Preserve confirmed state and surface a scoped blocked/retryable result. |
| Work is retried or concurrent | Treat already-completed effects as idempotent and avoid any duplicate transition. |

sad.md §6, T9, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named integration check “hand off staging idempotently, require canonical ready verdict and deny production effects” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
