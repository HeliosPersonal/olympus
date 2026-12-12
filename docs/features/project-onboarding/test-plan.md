---
status: "Draft"
owner: "Olympus"
reviewers: ["Tech Lead", "Security Lead"]
updated_at: "2026-12-12"
feature_size: "M"
---

# Test plan — Existing repository onboarding

## Levels

Use unit checks for pure validation, integration checks with an isolated persistent store, contract checks for external message shapes, and browser journeys through the actual role-gated views.

## AC coverage

| AC (spec.md §5) | Test name (intent-based) | Level | Expected outcome |
|---|---|---|---|
| AC-01 | read fixtures from provider | contract | Olympus shows the canonical repository and pinned source revision. |
| AC-02 | normalize trigger evidence with unknowns | unit | Olympus shows each supported trigger and its source file and marks unresolved bindings as unknown. |
| AC-03 | reject invalid binding selection | unit | Olympus explains the invalid binding and preserves the previous project configuration. |
| AC-04 | restore and expire a pinned inventory preview | integration | Olympus shows the same pinned revision until the preview expires or is replaced. |
| AC-05 | confirm registration idempotently | integration | Olympus keeps a single project and returns its current registration result. |
| AC-06 | deny observer onboarding attempts | integration | Olympus denies the action and no provider mutation or registration occurs. |
| AC-07 | show rescan differences before confirmation | e2e-through-UI | Olympus shows previous and new values separately and the active bindings stay unchanged pending confirmation. |
| AC-08 | recover discovery without losing approved records | e2e-through-UI | Olympus shows a retryable error and previous project records remain available. |

## Edge cases / error paths

- AC-03: an owner supplies a duplicate environment or an invalid namespace binding → Olympus explains the invalid binding and preserves the previous project configuration.
- AC-06: an observer can read the application portfolio → Olympus denies the action and no provider mutation or registration occurs.
- AC-08: the repository metadata service is temporarily unavailable → Olympus shows a retryable error and previous project records remain available.

## Test data

Use synthetic organizations, repositories, credentials, roles, targets, event identifiers and opaque evidence locators. Give each integration run a disposable database; fixture simulations own external effects and discard them with the test. Prove provider responses marked uncertain are never interpreted as verified writes.

## NFR validation (load)

<!-- N/A: no numeric NFR -->

## CI placement

Run unit, integration and contract tests on every candidate change. Run the browser journeys for affected views before merging. Treat a live adapter check as a separate authorized readiness operation. Any skipped live check must be reported.

Base-ref fixture: choose a nondefault branch and confirm its canonical ref. Move it after discovery and verify run intake pins the new commit. Delete or rename the branch and assert the intake blocks. Omitted branch input pins the provider default branch name at preview, not forever to its discovery commit.
