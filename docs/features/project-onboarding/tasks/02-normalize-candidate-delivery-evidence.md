---
id: "T2"
title: "Normalize candidate delivery evidence"
layer: "domain"
deps: ["T1"]
blocks: ["T4"]
acs: ["AC-02"]
files_hint: ["project-onboarding/inventory.js", "test/project-inventory.test.js"]
owner: "Fast implementer; escalate if fixtures fail"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T2 — Normalize candidate delivery evidence

## Place in the sequence

Wave 2. Requires T1 (Read canonical repository metadata). Blocks T4 (Persist previews with revision checks).

## Why (user story)

### US-02: Review the discovered release path

**As a** Owner
**I want** to inspect evidence for detected delivery triggers
**So that** I can tell what was detected and what needs confirmation

spec.md §4, US-02, verbatim — [story](../spec.md#us-02-review-the-discovered-release-path).

## Inlined context

Normalize source-relative evidence from bounded tracked metadata; permit multiple environments and source types. Treat the production trigger as evidence, not a workflow permission.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T2, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

No DB changes. This card defines inputs for the corresponding guarded persistence task.

Inventory contains normalized triggers, namespace candidates and source-relative evidence pointers.

sad.md §5, T2, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T2, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-02 (US-02) — cross-context

**Given** repository files describe workflow triggers and environment overlays
**When** the owner reviews detected delivery evidence
**Then** Olympus shows each supported trigger and its source file and marks unresolved bindings as unknown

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

The named unit check “normalize trigger evidence with unknowns” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
