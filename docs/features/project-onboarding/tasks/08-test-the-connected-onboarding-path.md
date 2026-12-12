---
id: "T8"
title: "Test the connected onboarding path"
layer: "tests"
deps: ["T7"]
blocks: []
acs: ["AC-08"]
files_hint: ["tests/project-onboarding.spec.js", "test/fixtures/project-onboarding/"]
owner: "Balanced test author"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T8 — Test the connected onboarding path

## Place in the sequence

Wave 7. Requires T7 (Add the review and confirmation view). Blocks None.

## Why (user story)

### US-08: Keep stalled registration recoverable

**As a** Owner
**I want** to retry discovery after a metadata outage
**So that** an interrupted import leaves existing projects usable

spec.md §4, US-08, verbatim — [story](../spec.md#us-08-keep-stalled-registration-recoverable).

## Inlined context

Exercise local provider fixtures for the Constant Learning release path, unavailable provider, ambiguous deployment bindings, and default branch movement after discovery. Confirm that run intake uses the fresh baseSourceSha even when discoverySha is unchanged. Assert no write provider method is invoked.

Use read-only review before local registration. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T8, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-read-only-review-before-local-registration.md).

## Data delta

Use a synthetic installation with a known discovery SHA; keep live discovery as read-only smoke.

sad.md §5, T8, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Internal — no API surface owned by this card. Preserve the documented provider and service boundaries.

sad.md §5, T8, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-08 (US-08) — error

**Given** the repository metadata service is temporarily unavailable
**When** the owner requests or retries discovery
**Then** Olympus shows a retryable error and previous project records remain available

spec.md §5, AC-08, verbatim — [criterion](../spec.md#5-acceptance-criteria).

## Checklist

- Exercise an explicitly selected nondefault branch, default-branch omission, branch movement between preview and run start, and deletion or rename. Verify the start is blocked when the confirmed ref no longer resolves.

- [ ] Read the live repository and confirm the indicated insertion points.
- [ ] Add the named failure or acceptance test first.
- [ ] Implement the smallest bounded change. Reuse existing roles, data and UI primitives.
- [ ] Run the build and relevant suite and capture actual output.

## Edge cases

| Case | Expected behavior |
|---|---|
| Evidence is insufficient or provider is unavailable | Preserve confirmed state and surface a scoped blocked/retryable result. |
| Work is retried or concurrent | Treat already-completed effects as idempotent and avoid any duplicate transition. |

sad.md §6, T8, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named e2e-through-UI check “recover discovery without losing approved records” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
