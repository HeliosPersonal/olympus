---
id: "T4"
title: "Pin task revision through canonical Start"
layer: "wiring"
deps: ["T2", "T3"]
acs: ["AC-03", "AC-04"]
files_hint: ["task-workspace/start.js", "test/task-workspace-run-link.test.js"]
status: "todo"
blocks: ["T5", "T6"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T4 — Pin task revision through canonical Start

## Scope

After execution owner accepts the additive expected-task-revision contract, wire Start to canonical durable execution, with scope, immutable revision and replay tests. Prove an active run retains original inputs after owner edits.

Acceptance: AC-03, AC-04. Named checks: TW-T03, TW-T04.

Dependencies: T2, T3.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
