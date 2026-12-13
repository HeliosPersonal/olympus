---
id: "T4"
title: "Build sign-in, account and access screens"
layer: "ui"
deps: ["T2", "T3"]
acs: ["AC-02", "AC-03", "AC-05"]
files_hint: ["workspace-identity.jsx", "src/main.jsx", "tests/workspace-identity.spec.js"]
status: "todo"
blocks: ["T5"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T4 — Build sign-in, account and access screens

## Scope

Wire identity UI to authorized redacted projections, observer read-only affordances, English default and local locale. Validate keyboard path, safe return, expired and unconfigured provider states in browser fixtures at both named widths.

Acceptance: AC-02, AC-03, AC-05. Named checks: WI-T04.

Dependencies: T2, T3.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)
