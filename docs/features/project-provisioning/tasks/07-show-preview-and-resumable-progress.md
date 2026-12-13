---
id: "T7"
title: "Show preview and resumable progress"
layer: "ui"
deps: ["T4", "T6"]
blocks: ["T8"]
acs: ["AC-07"]
files_hint: ["src/ui/operations.jsx", "src/main.jsx", "tests/project-provisioning.spec.js"]
owner: "Balanced implementer"
estimate: "S"
context_budget: "S"
status: "todo"
step: ""
---

# T7 — Show preview and resumable progress

## Place in the sequence

Wave 6. Requires T4 (Guard and confirm a current plan), T6 (Propose Helios placement and register). Blocks T8 (Exercise an authorized dry run end to end).

## Why (user story)

### US-07: Retry a recoverable plan from the portal

**As a** Owner
**I want** to see completed and blocked steps and retry unfinished work
**So that** I can recover the same plan safely

spec.md §4, US-07, verbatim — [story](../spec.md#us-07-retry-a-recoverable-plan-from-the-portal).

## Inlined context

Use SCR-01 and SCR-02 from the [screen manifest](../screens.md) and their listed states.

screens.md §Screens, SCR-01 and SCR-02, abridged.

Reuse New Project form, preview panel, status tags and evidence links. Add read-only preview, confirm, progress, conflict and retry states; project inventory must remain usable while progress is pending.

Use confirmed plans with durable idempotent steps. Work against synthetic inputs and isolate provider effects. Keep workspace scope and sanitized evidence. Resolve a contradiction against the sources before building.

sad.md §§5–6, T7, abridged — [SAD §§5–6](../sad.md#5-building-block-view) · [ADR 0001](../adr/0001-use-confirmed-plans-with-durable-idempotent-steps.md).

## Data delta

Read steps with plan ID and submit retry for confirmed retryable state only.

sad.md §5, T7, abridged — [building blocks](../sad.md#5-building-block-view).

## API contract

Resolve request and response types against [OpenAPI](../contracts/openapi.yaml).

contracts/openapi.yaml paths, active operation, abridged.

POST /api/projects/provisioning/preview accepts name, intent, starter ID and desired environment IDs. GET /api/projects/provisioning/:planId returns sanitized plan and step state. POST /api/projects/provisioning/:planId/confirm accepts the exact fingerprint and expected revision. POST /api/projects/provisioning/:planId/retry resumes a retryable confirmed execution. 403 denies non-admin or out-of-scope targets, 409 is stale/conflicting plan, 422 is invalid plan.

sad.md §5, T7, abridged — [interface](../sad.md#5-building-block-view).

## Acceptance criteria

### AC-07 (US-07) — happy path

**Given** a confirmed plan stops after completing an external step
**When** the owner inspects progress and retries
**Then** Olympus shows unchanged completed steps, the current blocker and a retry of only the remaining work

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

The named e2e-through-UI check “resume only incomplete provision steps” passes and the task records build and relevant suite output.

[Named test and fixture guidance](../test-plan.md#ac-coverage). Report skipped live verification explicitly. Execute only authorized changes within the listed task paths.
