---
id: "T6"
title: "Propose Helios placement and register"
layer: "app"
deps: ["T5"]
blocks: ["T7", "T9"]
acs: ["AC-06"]
files_hint: ["project-provisioning/finalize.js", "test/provisioning-finalize.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T6 — Propose Helios placement and register

## Place in the sequence

Wave 5. Requires T5 (Reconcile private repository creation). Blocks T7 (Show preview and resumable progress), T9 (Hand off the first approved staging rollout).

## Why (user story)

### US-06: Open the Helios target proposal

**As a** Owner
**I want** to see the new project and its Helios proposal
**So that** I can review environment placement before any deploy

spec.md §4, US-06, verbatim — [story](../spec.md#us-06-open-the-helios-target-proposal).

## Inlined context

Resume or create exactly one desired-state proposal using the verified repository result and mappings. Register the project only when both durable locators are available; no merge or rollout calls in registration.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T6, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

See `provision_plans`, `provision_steps`, `provisioning_stage_handoffs` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Persist provider outcome and pending project state, and link both to the confirmed plan.

sad.md §5, T6, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T6, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-06 (US-06) — cross-context

**Given** a private starter repository exists and the plan reaches placement
**When** the placement step completes
**Then** Olympus links one Helios proposal, shows the registered project as pending deployment and does not change any live target

spec.md §5, AC-06, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- [ ] Read the live repository and confirm the indicated insertion points.
- [ ] Add the named failure or acceptance test first.
- [ ] Implement the smallest bounded change. Reuse existing roles, data and UI primitives.
- [ ] Run the build and relevant suite and capture actual output.

## Edge cases

| Case | Expected behavior |
|---|---|
| Evidence is insufficient or provider is unavailable | Preserve confirmed state and surface a scoped blocked/retryable result. |
| Work is retried or concurrent | Treat already-completed effects as idempotent and avoid any duplicate transition. |

sad.md §6, T6, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named integration check “record a single proposal and registration” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
