---
id: "T1"
title: "Stage task revision and evidence link persistence"
layer: "migration"
deps: []
acs: ["AC-03", "AC-06"]
files_hint: ["docs/features/task-workspace/migrations/01_task_workspace.down.sql", "docs/features/task-workspace/migrations/01_task_workspace.up.sql", "task-workspace/store.js", "test/task-workspace-store.test.js"]
status: "todo"
blocks: ["T2", "T3"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T1 — Stage task revision and evidence link persistence

## Scope

Promote only the approved additive up/down pair. Verify stable task revisions, scoped foreign keys, legacy-record preservation, archive fixture segregation and rollback on a disposable database.

Acceptance: AC-03, AC-06. Named checks: TW-T06.

Dependencies: None within this package.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)

Staged fixture inputs: [01_task_workspace.down.sql](../migrations/01_task_workspace.down.sql) and [01_task_workspace.up.sql](../migrations/01_task_workspace.up.sql).
