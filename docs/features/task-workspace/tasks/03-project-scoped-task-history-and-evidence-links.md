---
id: "T3"
title: "Project scoped task, history and evidence links"
layer: "ports"
deps: ["T1", "T2"]
acs: ["AC-01", "AC-05", "AC-06"]
files_hint: ["task-workspace/projections.js", "task-workspace/routes.js", "test/task-workspace-projections.test.js"]
status: "todo"
blocks: ["T4", "T5", "T6"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T3 — Project scoped task, history and evidence links

## Scope

Create server projections and handlers for scoped list, read and evidence traversal. Re-resolve parents and authoritative readiness. Explicitly label rehearsal history and exclude missing or revoked artifacts from a Ready result.

Acceptance: AC-01, AC-05, AC-06. Named checks: TW-T01, TW-T04, TW-T06.

Dependencies: T1, T2.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
