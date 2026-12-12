---
id: "T3"
title: "Validate owner binding selections"
layer: "domain"
deps: []
blocks: ["T5"]
acs: ["AC-03"]
files_hint: ["project-onboarding/bindings.js", "test/project-bindings.test.js"]
owner: "Fast implementer; escalate if fixtures fail"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T3 — Validate owner binding selections

## Place in the sequence

Wave 1. Requires None. Blocks T5 (Confirm exactly one registration).

## Why (user story)

### US-03: Correct the discovered target bindings

**As a** Owner
**I want** to review and correct the targets for this project
**So that** existing projects can use one target or separate cluster and secret environments

spec.md §4, US-03, verbatim — [story](../spec.md#us-03-correct-the-discovered-target-bindings).

## Inlined context

Require unique environment IDs per project, keep a separate nullable Infisical binding, and reject reserved/mismatched namespace claims. Preserve the stored environment selection unless explicitly changed.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T3, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

No DB changes. This card defines inputs for the corresponding guarded persistence task.

Keep environment rows and Infisical binding as distinct fields; no image digest is assumed.

sad.md §5, T3, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T3, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-03 (US-03) — error

**Given** an owner supplies a duplicate environment or an invalid namespace binding
**When** they attempt to confirm the review
**Then** Olympus explains the invalid binding and preserves the previous project configuration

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

The named unit check “reject invalid binding selection” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
