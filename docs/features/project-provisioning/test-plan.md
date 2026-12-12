---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Test plan — Provision a starter project

## Levels

Use unit checks for pure validation, integration checks with an isolated persistent store, contract checks for external message shapes, and browser journeys through the actual role-gated views.

## AC coverage

| AC (spec.md §5) | Test name (intent-based) | Level | Expected outcome |
|---|---|---|---|
| AC-01 | pin the selected starter version | unit | Olympus identifies the starter version and intended private repository. |
| AC-02 | show a collision before making writes | unit | Olympus identifies the conflict and leaves the existing resource untouched. |
| AC-03 | preview without contacting write adapters | integration | Olympus shows those proposed resources without creating anything outside Olympus. |
| AC-04 | refuse observer and stale plan confirmation | integration | Olympus denies the operation and nothing starts on their behalf. |
| AC-05 | reconcile a lost repository response | contract | Olympus reconciles the already-owned repository and never creates a duplicate. |
| AC-06 | record a single proposal and registration | integration | Olympus links one Helios proposal, shows the registered project as pending deployment and does not change any live target. |
| AC-07 | resume only incomplete provision steps | e2e-through-UI | Olympus shows unchanged completed steps, the current blocker and a retry of only the remaining work. |
| AC-08 | separate dry run from live creation | e2e-through-UI | Olympus identifies simulation and records useful evidence without claiming live project creation. |
| AC-09 | hand off staging idempotently, require canonical ready verdict and deny production effects | integration | Concurrent retries reserve exactly one starter task/run. Wrong run, digest, generation or profile, missing observation and smoke-only success leave the plan unverified. A matching canonical ready verdict verifies staging; no production action is offered. |

## Edge cases / error paths

- AC-02: a proposed repository or namespace collides with existing ownership → Olympus identifies the conflict and leaves the existing resource untouched.
- AC-04: an observer attempts to confirm an owner-created plan → Olympus denies the operation and nothing starts on their behalf.
- AC-08: the live provider bindings are unavailable → Olympus identifies simulation and records useful evidence without claiming live project creation.

## Test data

Use synthetic organizations, repositories, credentials, roles, targets, event identifiers and opaque evidence locators. Give each integration run a disposable database; fixture simulations own external effects and discard them with the test. Prove provider responses marked uncertain are never interpreted as verified writes.

## NFR validation (load)

<!-- N/A: no numeric NFR -->

## CI placement

Run unit, integration and contract tests on every candidate change. Run the browser journeys for affected views before merging. Treat a live adapter check as a separate authorized readiness operation. Any skipped live check must be reported.
