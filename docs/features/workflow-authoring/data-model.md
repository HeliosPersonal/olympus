# Data model — Workflow authoring and agent policies

| Record | Identity and invariants |
|---|---|
| Workflow | Workspace, project and workflow ID, with a pointer to current active revision. |
| Draft | Expected draft revision, nodes, typed edges, ordered targets, policies and layout. Each edit increments its revision. |
| Node and edge | Stable node ID, typed versioned kind with declared sockets, unique edge tuple. Deployment nodes pin a selected environment ID. Explicit gate nodes declare gate kind and target, with policy version for verification, or required owner approval for the manual gate. Only type-compatible acyclic edges are allowed. |
| Layout | Finite coordinates keyed by node ID. Save and snapshot separately from dependency edges. |
| Target selection | Distinct ordered environment IDs. Publish pins verified environment binding, effective protection, and release policy revisions. |
| Model policy | Exact runtime and detected model ID, catalogue revision, token/cost ceiling with units, explicit equivalents and separate grant policy ref. |
| Published revision | Immutable workflow version, normalized graph and layout, pinned external dependencies and audit reference. Request key is scoped to workflow and canonical input. |

## Persistence and compatibility
Retain demo records as historical fixtures. Never infer real active workflows from mock data. Migrations append new records and reversible fixture snapshots before enabling authoritative writes. A retained run or audit reference prevents hard deletion.

[Staged SQLite up](migrations/01_create_workflow_authoring.up.sql) · [Staged SQLite down](migrations/01_create_workflow_authoring.down.sql)

The DDL enforces scoped identities, append-only published revisions, one activation pointer and one run pin per scoped run. It stores a fingerprint of a canonical non-secret publish request to distinguish exact retries from conflicts. The repository must compare draft and active revisions and write the result and audit in one transaction. Graph, target and role checks remain application policies.
