---
id: "T6"
title: "Verify task workspace continuity and authority boundaries"
layer: "tests"
deps: ["T3", "T4", "T5"]
acs: ["AC-04", "AC-05", "AC-06", "AC-07"]
files_hint: ["test/task-workspace-contract.test.js", "tests/task-workspace.spec.js"]
status: "todo"
blocks: []
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T6 — Verify task workspace continuity and authority boundaries

## Scope

Exercise identical replay, long-lived run after closing browser, evidence round trips, projection on replacement, rehearsal exclusion and observer denials. Verify durable runner with its own tests if available and report distinct live hold.

Acceptance: AC-04, AC-05, AC-06, AC-07. Named checks: TW-T04, TW-T05, TW-T06.

Dependencies: T3, T4, T5.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
