# Test plan — Environment and integration administration

## Fixture and policy scope
Use an isolated workspace with an owner, observer and unrelated project. Use versioned fake provider receipts. Denied actions must produce zero external calls except explicit approved read probes. Capture before/after state and audit. Provider fixtures contain synthetic values. Build and execute only after worktree and dispatch authorization pass.

## AC coverage
| Case | Criteria | Required assertions | Planned command from owning checkout |
|---|---|---|---|
| T1 · binding-revision-store | AC-01 | Create standalone and custom bindings without deployment, compare expected versions, preserve migration and rollback fixture. | node --test test/environment-integrations-binding-revision-store.test.js |
| T2 · target-retirement-policy | AC-02 | Race retirement with a run or promotion claim; keep old records and preserve class under rename. Use guarded proposal ownership, project matching and expiry. | node --test test/environment-integrations-target-retirement-policy.test.js |
| T3 · integration-probes | AC-03 | Cover GitHub, Kubernetes, Infisical and personal Azure fixtures with allowed, expired, restricted, revoked and cross-provider operations. | node --test test/environment-integrations-integration-probes.test.js |
| T4 · scoped-diagnostics | AC-04 | Exercise allowed diagnostic, wrong namespace, Kubernetes secrets and exec denial, observer API and evidence redaction. | node --test test/environment-integrations-scoped-diagnostics.test.js |
| T5 · secret-operation-journal | AC-05, AC-07 | Exercise fixture CRUD and separate starter environment/reference creation with loss after creation, missing grant, version checks, conflicting reference, exact reconciliation and zero value leakage. Test changed-handle replay and mismatched recipient/attempt. | node --test test/environment-integrations-secret-operation-journal.test.js |
| T6 · production-only-evidence | AC-06 | Reject no policy, cross-workspace/project/target receipt, stale or superseded evidence ID/revision, different digest and bypass claims. Verify typed handoff into promotion and regression of the pilot path that consumes stagingEvidenceId. | node --test test/environment-integrations-production-only-evidence.test.js |
| T7 · environment-admin-ui | AC-01, AC-02, AC-03, AC-04, AC-05, AC-06, AC-07 | Cover view roles, stale probes, blocked retirement, denied operations and distinct approval in responsive keyboard browser fixtures. | npx playwright test tests/environment-integrations.spec.js |

## Staged schema verification
Apply the paired [up](migrations/01_create_environment_integrations.up.sql) and [down](migrations/01_create_environment_integrations.down.sql) files on memory-backed SQLite with foreign keys enabled. Compare legacy schema and rows before and after each direction. Reject duplicate replay keys and references that cross workspace/project/target boundaries. Check up → down → up before promoting SQL. Local SQL checks cover constraints and reversibility. Runtime authorization and conditional writes require their application tests.

## Release evidence
- Zero cross-project or denied write side effects across the fixture matrix. Compare operation counts, state versions and audit before/after.
- Production-path denial holds even with missing dependencies or changed display names. Historic projections remain linked by pinned IDs and revision.
- Route, provider and role changes between check and action rerun current authorization. Make expiry/staleness visible.
- Owner and reviewer acceptance of actual live integration and target proofs is separate from local fixture results. Unrun mandatory checks hold the affected dispatch.

[Runtime branch mapping](sequences.md) · [Task tracker](tasks/tracker.md) · [Product acceptance](../../product-acceptance.md)

[Binding and grant authority](contracts/grant-and-binding-authority.md) · [Protected value channel](contracts/secret-value-channel.md) · [Provisioning and promotion handoffs](contracts/provisioning-and-promotion.md)
