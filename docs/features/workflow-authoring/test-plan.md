# Test plan — Workflow authoring and agent policies

## Fixture and policy scope
Use an isolated workspace with an owner, observer and unrelated project. Use versioned fake provider receipts. Denied actions must produce zero external calls except explicit approved read probes. Capture before/after state and audit. Provider fixtures contain synthetic values. Build and execute only after worktree and dispatch authorization pass.

## AC coverage
| Case | Criteria | Required assertions | Planned command from owning checkout |
|---|---|---|---|
| T1 · typed-graph-validator | AC-02 | Deterministic cycle/socket/join/unreachable diagnostics for fixture permutations. | node --test test/workflow-authoring-typed-graph-validator.test.js |
| T2 · target-release-policy | AC-03 | Test staged, custom and production-only chains, deployment node bindings and bypass branches. Allow visible release-blocked publication without equivalent policy. Verify zero production dispatch until exact proof and approval. | node --test test/workflow-authoring-target-release-policy.test.js |
| T3 · runtime-policy | AC-04 | Prove disappearance, valid replacement, out-of-budget fallback and permission non-escalation for both adapter fixtures. | node --test test/workflow-authoring-runtime-policy.test.js |
| T4 · workflow-revision-store | AC-05 | Prove CAS, idempotent response, active version uniqueness, run pinning and rollback of fixture persistence. | node --test test/workflow-authoring-workflow-revision-store.test.js |
| T5 · workflow-authoring-api | AC-06 | Test observer, expired session and foreign-project actions against every direct endpoint. | node --test test/workflow-authoring-workflow-authoring-api.test.js |
| T6 · workflow-editor | AC-01 | Exercise pointer/keyboard execution parity, independent coordinates and required join behavior. Replay a durable stage event and verify live-state animation. Reduced motion retains the same readable state, focus and evidence links. | npx playwright test tests/workflow-authoring.spec.js |

## Staged schema verification
Apply the paired [up](migrations/01_create_workflow_authoring.up.sql) and [down](migrations/01_create_workflow_authoring.down.sql) files on memory-backed SQLite with foreign keys enabled. Compare legacy schema and rows before and after each direction. Reject duplicate replay keys and references that cross workspace/project/target boundaries. Check up → down → up before promoting SQL. Local SQL checks cover constraints and reversibility. Runtime authorization and conditional writes require their application tests.

## Release evidence
- Zero cross-project or denied write side effects across the fixture matrix. Compare operation counts, state versions and audit before/after.
- Production-path denial holds even with missing dependencies or changed display names. Historic projections remain linked by pinned IDs and revision.
- Route, provider and role changes between check and action rerun current authorization. Make expiry/staleness visible.
- Owner and reviewer acceptance of actual live integration and target proofs is separate from local fixture results. Unrun mandatory checks hold the affected dispatch.

[Runtime branch mapping](sequences.md) · [Task tracker](tasks/tracker.md) · [Product acceptance](../../product-acceptance.md)
