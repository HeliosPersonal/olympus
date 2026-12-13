---
id: "T2"
title: "Implement three intake modes and revision commands"
layer: "app"
deps: ["T1"]
acs: ["AC-02", "AC-03"]
files_hint: ["task-workspace/intake.js", "task-workspace/commands.js", "test/task-workspace-intake.test.js"]
status: "todo"
blocks: ["T3", "T4", "T5"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T2 — Implement three intake modes and revision commands

## Scope

Validate partial drafts and distinct quick, structured and defect queue rules, then append scoped revisions under expected revision. A stale or invalid mode command cannot mutate a saved task.

Acceptance: AC-02, AC-03. Named checks: TW-T02, TW-T03.

Dependencies: T1.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
