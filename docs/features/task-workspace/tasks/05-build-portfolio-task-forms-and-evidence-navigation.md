---
id: "T5"
title: "Build portfolio, task forms and evidence navigation"
layer: "ui"
deps: ["T2", "T3", "T4"]
acs: ["AC-01", "AC-02", "AC-05", "AC-07"]
files_hint: ["task-workspace.jsx", "src/main.jsx", "tests/task-workspace.spec.js"]
status: "todo"
blocks: ["T6"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T5 — Build portfolio, task forms and evidence navigation

## Scope

Wire stable project/task navigation, three intake modes, keyboard behavior and meaningful empty, denied and rehearsal states. Verify the browser journeys and reflected next actors at narrow and desktop sizes.

Acceptance: AC-01, AC-02, AC-05, AC-07. Named checks: TW-T01, TW-T02, TW-T05.

Dependencies: T2, T3, T4.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
