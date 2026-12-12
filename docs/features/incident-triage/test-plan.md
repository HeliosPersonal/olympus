---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "M"
---

# Test plan — Evidence-backed incident triage

## Levels

Use unit checks for pure validation, integration checks with an isolated persistent store, contract checks for external message shapes, and browser journeys through the actual role-gated views.

## AC coverage

| AC (spec.md §5) | Test name (intent-based) | Level | Expected outcome |
|---|---|---|---|
| AC-01 | record a typed signal for a known environment | unit | The incident inbox shows its source, project and environment. |
| AC-02 | untrusted source cannot enqueue evidence | integration | The system denies ingestion and keeps incident state unchanged. |
| AC-03 | collapse concurrent duplicate signal deliveries | integration | One observation is recorded, and reusing that identity with conflicting content is rejected. |
| AC-04 | keep missing or mismatched rollout evidence unverified | contract | The finding remains unverified and shows the reason without claiming that a particular release caused it. |
| AC-05 | create one task across repeated owner actions | integration | One task exists with the incident and evidence reference and cannot trigger deployment automatically. |
| AC-06 | refuse observer issue linking | integration | The observer can still read permitted evidence but cannot create or change the linked item. |
| AC-07 | keep sensitive evidence out of review | e2e-through-UI | Olympus shows only permitted evidence and explains when the finding is unverified. |
| AC-08 | keep different targets separate across replay | e2e-through-UI | The separate target scopes retain their own findings, evidence and links. |

## Edge cases / error paths

- AC-02: an unapproved source submits a signal for any project → the system denies ingestion and keeps incident state unchanged.
- AC-06: an observer opens a verified incident and attempts to create a follow-up → the observer can still read permitted evidence but cannot create or change the linked item.
- AC-07: a signal report contains unsupported or sensitive payload fields → Olympus shows only permitted evidence and explains when the finding is unverified.

## Test data

Use synthetic organizations, repositories, credentials, roles, targets, event identifiers and opaque evidence locators. Give each integration run a disposable database; fixture simulations own external effects and discard them with the test. Prove provider responses marked uncertain are never interpreted as verified writes.

## NFR validation (load)

<!-- N/A: no numeric NFR -->

## CI placement

Run unit, integration and contract tests on every candidate change. Run the browser journeys for affected views before merging. Treat a live adapter check as a separate authorized readiness operation. Any skipped live check must be reported.
