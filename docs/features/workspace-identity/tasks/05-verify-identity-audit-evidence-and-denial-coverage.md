---
id: "T5"
title: "Verify identity audit evidence and denial coverage"
layer: "tests"
deps: ["T3", "T4"]
acs: ["AC-04", "AC-06"]
files_hint: ["test/workspace-access-audit.test.js", "tests/workspace-identity.spec.js"]
status: "todo"
blocks: []
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T5 — Verify identity audit evidence and denial coverage

## Scope

Verify raw provider and session sentinel absence, attributable event fields and zero dispatch/modification for denied API calls. Record mock and live-provider results independently.

Acceptance: AC-04, AC-06. Named checks: WI-T03, WI-T05.

Dependencies: T3, T4.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
