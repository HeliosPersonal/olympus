---
id: "T3"
title: "Persist a read-only immutable preview"
layer: "migration"
deps: ["T1", "T2"]
blocks: ["T4"]
acs: ["AC-03"]
files_hint: ["docs/features/project-provisioning/migrations/01_create_provisioning_records.up.sql", "docs/features/project-provisioning/migrations/01_create_provisioning_records.down.sql", "project-provisioning/plans.js", "test/provisioning-preview.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T3 — Persist a read-only immutable preview

## Place in the sequence

Wave 2. Requires T1 (Resolve one versioned starter fixture), T2 (Validate safe planned resource identities). Blocks T4 (Guard and confirm a current plan).

## Why (user story)

### US-03: Inspect the planned external effects

**As a** Owner
**I want** to see the complete plan before execution
**So that** I can approve the exact resources that will be created

spec.md §4, US-03, verbatim — [story](../spec.md#us-03-inspect-the-planned-external-effects).

## Inlined context

Persist normalized input, expiry and immutable deterministic fingerprint. Audit preview as read-only state. Treat new plan inputs as a new immutable plan.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T3, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

Staged SQL: [up](../migrations/01_create_provisioning_records.up.sql) and [down](../migrations/01_create_provisioning_records.down.sql). Promote together using the repository migration convention. Revert on a disposable fixture only.

See `provision_plans`, `provision_steps`, `provisioning_stage_handoffs` in the [data model](../data-model.md#entities) for field and key definitions applicable to this operation.

data-model.md §Entities, active operation, abridged.

Persist ProvisionPlan preview identity, mutable status and frozen plan payload.

sad.md §5, T3, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T3, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-03 (US-03) — cross-context

**Given** an owner has generated a plan with repository and cluster targets
**When** they inspect or refresh its preview
**Then** Olympus shows those proposed resources without creating anything outside Olympus

spec.md §5, AC-03, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T3, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

- Apply and revert the staged migration on an isolated SQLite fixture without changing legacy workspace rows, then pass test/provisioning-preview.test.js.

The named integration check “preview without contacting write adapters” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
