---
id: "T2"
title: "Validate safe planned resource identities"
layer: "domain"
deps: []
blocks: ["T3"]
acs: ["AC-02"]
files_hint: ["project-provisioning/plan.js", "test/provisioning-plan.test.js"]
owner: "Fast implementer; escalate if fixtures fail"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T2 — Validate safe planned resource identities

## Place in the sequence

Wave 1. Requires None. Blocks T3 (Persist a read-only immutable preview).

## Why (user story)

### US-02: Review the intended resource names

**As a** Owner
**I want** to review project and environment names
**So that** my project does not collide with another workspace or cluster resource

spec.md §4, US-02, verbatim — [story](../spec.md#us-02-review-the-intended-resource-names).

## Inlined context

Check DNS namespace and canonical organization repository slugs, project-owned claims and configured private visibility. Separate cluster environment IDs from Infisical bindings.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T2, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

No DB changes. This card defines inputs for the corresponding guarded persistence task.

Plan output contains the exact ownership claims, environment mapping and reference metadata.

sad.md §5, T2, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T2, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-02 (US-02) — error

**Given** a proposed repository or namespace collides with existing ownership
**When** the owner prepares the plan
**Then** Olympus identifies the conflict and leaves the existing resource untouched

spec.md §5, AC-02, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T2, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named unit check “show a collision before making writes” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
