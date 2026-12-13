---
id: "T1"
title: "Stage identity, membership and session persistence"
layer: "migration"
deps: []
acs: ["AC-01", "AC-03", "AC-05"]
files_hint: ["docs/features/workspace-identity/migrations/01_workspace_identity.down.sql", "docs/features/workspace-identity/migrations/01_workspace_identity.up.sql", "identity/store.js", "test/workspace-identity-store.test.js"]
status: "todo"
blocks: ["T2", "T3"]
owner: "Balanced implementer"
estimate: "S"
step: ""
---

# T1 — Stage identity, membership and session persistence

## Scope

Create a fenced transactional owner claim and scoped session/membership storage. Promote the staged up/down pair only after this draft is accepted. Verify SQLite apply and revert, stable legacy rows and one-owner uniqueness with a competing seed.

Acceptance: AC-01, AC-03, AC-05. Named checks: WI-T01, WI-T02.

Dependencies: None within this package.

## Completion evidence

- Execute the named acceptance tests before marking the task complete.
- Record the actual build, tests and fixture or live-gate status.
- Obtain independent review and update this card and its tracker together.

## References

[Canonical acceptance](../spec.md#3-user-stories-and-acceptance) · [Design](../sad.md) · [Sequences](../sequences.md) · [API](../contracts/openapi.yaml) · [Verification plan](../test-plan.md)

Staged fixture inputs: [01_workspace_identity.down.sql](../migrations/01_workspace_identity.down.sql) and [01_workspace_identity.up.sql](../migrations/01_workspace_identity.up.sql).
