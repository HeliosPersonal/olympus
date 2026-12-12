---
id: "T5"
title: "Reconcile private repository creation"
layer: "infra"
deps: ["T4"]
blocks: ["T6"]
acs: ["AC-05"]
files_hint: ["project-provisioning/github.js", "test/provisioning-repo-reconcile.test.js"]
owner: "Balanced implementer with independent judgment review"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T5 — Reconcile private repository creation

## Place in the sequence

Wave 4. Requires T4 (Guard and confirm a current plan). Blocks T6 (Propose Helios placement and register).

## Why (user story)

### US-05: Recover a partially completed creation

**As a** Owner
**I want** to retry after an interrupted repository creation
**So that** Olympus avoids creating duplicates or adopting somebody else’s repository

spec.md §4, US-05, verbatim — [story](../spec.md#us-05-recover-a-partially-completed-creation).

## Inlined context

Reserve operation identity and normalize provider locators. Prove matching ownership and template evidence before adopting a result; otherwise block as conflict. Record private repo and pinned starter commit.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T5, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

See `provision_plans`, `provision_steps`, `provisioning_stage_handoffs` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Repository step stores idempotency key and locator, along with pinned template commit evidence.

sad.md §5, T5, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T5, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-05 (US-05) — domain invariant

**Given** repository creation succeeded but the result was not saved before interruption
**When** the execution resumes
**Then** Olympus reconciles the already-owned repository and never creates a duplicate

spec.md §5, AC-05, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T5, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named contract check “reconcile a lost repository response” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
