# Test plan — Portfolio features after the production-only proof

All listed checks are planned. Record actual commands, results, denied cases and skipped integration checks in the tracker.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | Plan fixture and browser cases for repeat import, inaccessible repo, stale preview and an unresolved target that blocks release. |
| AC-02 | [T2](tasks/t2.md) | Plan cross-project browser route checks for empty, blocked, stale and permission-denied data plus accessibility and one fast path from task to evidence. |
| AC-03 | [T3](tasks/t3.md) | Plan browser and PostgreSQL cases for cycles, concurrent edits, older revisions, export, and a running task that is unaffected by publication. |
| AC-04 | [T4](tasks/t4.md) | Plan positive and negative policy matrices including staging absent, arbitrary valid trigger names, version pinning, and an invalid or unknown equivalent-proof policy. |
| AC-05 | [T5](tasks/t5.md) | Plan rendered manifests, fixtures for label/target substitution, staging-to-production denial, staging smoke and observation, and actual staging gates for the chosen additional project. |
| AC-06 | [T6](tasks/t6.md) | Plan provider-contract and browser fixtures for stale confirmation, partial response, rerun, name collision, observer denial and no implicit production permissions. |
| AC-07 | [T7](tasks/t7.md) | Plan fixtures and browser checks for session, redemption scope, rotation, stale grants and redacted audit. Any live grant change requires separate authorization. |
| AC-08 | [T8](tasks/t8.md) | Plan ingestion and display tests for duplicate and out-of-order receipts, wrong scope, absent coverage, grouped metrics and cost corrections. |
| AC-09 | [T9](tasks/t9.md) | Plan an Azurite migration and round-trip fixture, integrity mismatch rejection, fallback, multi-worker recovery and private artifact authorization. |
| AC-10 | [T10](tasks/t10.md) | Plan cross-browser, API, workflow, OpenObserve and negative authorization proofs with live approvals reported separately. |
| AC-11 | [T11](tasks/t11.md) | Plan MCP contract tests for scoped API keys, expiry, revocation, draft-only creation, denied start and cross-project denial. |
| AC-12 | [T12](tasks/t12.md) | Plan profile publication, export, rollback to an earlier revision and permission-invariance tests. |
| AC-13 | [T13](tasks/t13.md) | Plan settings, language persistence, session revocation and safe return route checks. |
| AC-14 | [T14](tasks/t14.md) | Plan archive, binding revocation, payload removal, retained audit history and restore reconciliation tests. |
| AC-15 | [T15](tasks/t15.md) | Plan the per-project CI contract, bindings, release identity, deploy route, observation policy and the negative cross-project cases. Use the approved T6 provisioning plan for the new small project and both environments. |
| AC-16 | [T16](tasks/t16.md) | Plan a browser fixture for free-text submission, agent question and mention, owner reply and a visible revision of the same draft. Cover a complete brief, duplicate deliveries, stale edits, unrelated comments, failed agent jobs, observer and cross-project denial, and explicit Start. |

## AC-16 verification matrix

| Proof | Card and command |
|---|---|
| Atomic draft, job and thread writes, replay, stale lease and revision conflicts | [T17](tasks/t17.md) · `tools/sdd/postgres-fixture.sh cargo test -p olympus-postgres --test task_free_text --test postgres_schema` |
| Session, observer, project, thread and mention scope, replay and normal intake regression | [T18](tasks/t18.md) · `tools/sdd/postgres-fixture.sh cargo test -p olympus-api --test task_free_text --test task_intake` |
| Complete brief, clarification, reply, invalid result and job timeout with synthetic analyst | [T19](tasks/t19.md) · `tools/sdd/postgres-fixture.sh cargo test -p olympus-orchestrator --test task_free_text_worker` |
| Free text to draft, mention and reply, conflict review, retry and explicit Start | [T20](tasks/t20.md) · `tools/sdd/postgres-fixture.sh npm --prefix portal run e2e -- tests/task-intake.spec.js` |

[T21](tasks/t21.md) plans the live provider and enablement proof. [T22](tasks/t22.md) plans the separate owner-initiated comment flow.
