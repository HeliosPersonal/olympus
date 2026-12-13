---
id: "T6"
title: "Guard onboarding entry points"
layer: "wiring"
deps: ["T5"]
blocks: ["T7"]
acs: ["AC-06"]
files_hint: ["src/server/portal-api.js", "test/project-onboarding-http.test.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T6 — Guard onboarding entry points

## Place in the sequence

Wave 5. Requires T5 (Confirm exactly one registration). Blocks T7 (Add the review and confirmation view).

## Why (user story)

### US-06: Keep observer access read only

**As a** Observer
**I want** to inspect confirmed project metadata
**So that** I can understand releases without changing registration settings

spec.md §4, US-06, verbatim — [story](../spec.md#us-06-keep-observer-access-read-only).

## Inlined context

Use the current role gate on API before provider calls; derive workspace from the authenticated session. Keep preview/confirm responses sanitized.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T6, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

Bind onboarding preview/read/confirm to authenticated workspace; return authorization and stale-review errors as documented.

sad.md §5, T6, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/projects/onboarding/preview accepts a structured GitHub owner/repository identifier and optional ref. GET /api/projects/onboarding/:previewId reads the owner-visible preview. POST /api/projects/onboarding/:previewId/confirm accepts expectedRevision, environment bindings and an optional existing projectId. 403 denies observer mutation, 409 reports duplicate or stale revisions, 422 reports missing/invalid evidence or mismatched bindings. Return sanitized messages and never echo provider credentials.

sad.md §5, T6, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-06 (US-06) — authorization

**Given** an observer can read the application portfolio
**When** they attempt to start or confirm onboarding
**Then** Olympus denies the action and no provider mutation or registration occurs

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

The named integration check “deny observer onboarding attempts” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
