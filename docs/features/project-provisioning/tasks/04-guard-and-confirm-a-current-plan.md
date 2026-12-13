---
id: "T4"
title: "Guard and confirm a current plan"
layer: "ports"
deps: ["T3"]
blocks: ["T5", "T7"]
acs: ["AC-04"]
files_hint: ["src/server/portal-api.js", "project-provisioning/confirm.js", "test/provisioning-confirm.test.js"]
owner: "Balanced implementer with independent judgment review"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T4 — Guard and confirm a current plan

## Place in the sequence

Wave 3. Requires T3 (Persist a read-only immutable preview). Blocks T5 (Reconcile private repository creation), T7 (Show preview and resumable progress).

## Why (user story)

### US-04: Authorize a current provision plan

**As a** Observer
**I want** to see which actions are restricted
**So that** only the owner can authorize external project creation

spec.md §4, US-04, verbatim — [story](../spec.md#us-04-authorize-a-current-provision-plan).

## Inlined context

Check current owner session, project permissions, matching fingerprint, expiry and revision inside confirmation. Require server-side enablement for approved external adapters; the browser flag is never enough.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T4, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

Confirm accepts plan ID, exact fingerprint and expected revision. Persist the active execution and audit in one transition.

sad.md §5, T4, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/projects/provisioning/preview accepts name, intent, starter ID and desired environment IDs. GET /api/projects/provisioning/:planId returns sanitized plan and step state. POST /api/projects/provisioning/:planId/confirm accepts the exact fingerprint and expected revision. POST /api/projects/provisioning/:planId/retry resumes a retryable confirmed execution. 403 denies non-admin or out-of-scope targets, 409 is stale/conflicting plan, 422 is invalid plan.

sad.md §5, T4, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-04 (US-04) — authorization

**Given** an observer attempts to confirm an owner-created plan
**When** the attempt reaches Olympus
**Then** Olympus denies the operation and nothing starts on their behalf

spec.md §5, AC-04, verbatim — [criterion](../spec.md#5-acceptance-criteria).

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

sad.md §6, T4, abridged — [runtime](../sad.md#6-runtime-view).

## Definition of Done

The named integration check “refuse observer and stale plan confirmation” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
