---
id: "T7"
title: "Add the review and confirmation view"
layer: "ui"
deps: ["T6"]
blocks: ["T8"]
acs: ["AC-07"]
files_hint: ["src/ui/operations.jsx", "src/main.jsx", "tests/project-onboarding.spec.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T7 — Add the review and confirmation view

## Place in the sequence

Wave 6. Requires T6 (Guard onboarding entry points). Blocks T8 (Test the connected onboarding path).

## Why (user story)

### US-07: Compare confirmed and newly detected facts

**As a** Owner
**I want** to review differences before accepting a rescan
**So that** my existing bindings are not silently replaced

spec.md §4, US-07, verbatim — [story](../spec.md#us-07-compare-confirmed-and-newly-detected-facts).

## Inlined context

Use SCR-01 and SCR-02 from the [screen manifest](../screens.md) and their listed states.

screens.md §Screens, SCR-01 and SCR-02, abridged.

Reuse project creation dialog, forms, buttons and accessible status blocks; add an explicit Import existing repository route and identified review/confirmed/error states. A read-only rerender does not mutate.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T7, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

Read preview and confirmed record independently; confirm only with preview ID and expected revision.

sad.md §5, T7, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/projects/onboarding/preview accepts a structured GitHub owner/repository identifier and optional ref. GET /api/projects/onboarding/:previewId reads the owner-visible preview. POST /api/projects/onboarding/:previewId/confirm accepts expectedRevision, environment bindings and an optional existing projectId. 403 denies observer mutation, 409 reports duplicate or stale revisions, 422 reports missing/invalid evidence or mismatched bindings. Return sanitized messages and never echo provider credentials.

sad.md §5, T7, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-07 (US-07) — cross-context

**Given** a registered project has owner-confirmed bindings and discovery finds a changed candidate
**When** the owner opens the new review
**Then** Olympus shows previous and new values separately and the active bindings stay unchanged pending confirmation

spec.md §5, AC-07, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T7, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named e2e-through-UI check “show rescan differences before confirmation” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
