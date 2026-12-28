# Test plan — Constant Learning production-only proof

All listed checks are planned. Record actual commands, results, denied cases and skipped integration checks in the tracker.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | Run a read-only route inventory. Turn the discovered legacy and alternate paths into a denial matrix that covers push, dispatch, retry, stale approvals and neighboring workloads. |
| AC-02 | [T2](tasks/t2.md) | Exercise trigger fixtures and actionlint. Assert the build producer emits source SHA and digest, and its unauthorized paths produce no deployment. Assert the run name carries the Olympus operation key and an invalid key is rejected. Assert an olympus/* branch head is accepted and every other non-main ref is rejected. |
| AC-03 | [T3](tasks/t3.md) | Build the application, run its tests and exercise the disposable fixture for success, launch failure, unhealthy response, wrong digest and cleanup. |
| AC-04 | [T4](tasks/t4.md) | Run Rust contract tests for current, duplicate, wrong-producer, cross-project and superseded evidence. Verify that an unrelated successful QA run cannot qualify the candidate. Add an OIDC token from another workflow and a simulated evidence record. |
| AC-05 | [T5](tasks/t5.md) | Run PostgreSQL and API tests for concurrent, replayed, revoked and mismatched approvals. Run a browser check that no deploy request occurs before approval. Add stale-session, cross-site and relabelled production binding cases. |
| AC-06 | [T6](tasks/t6.md) | Run actionlint, infrastructure rendering and negative fixtures for missing approval, stale target, wrong digest, replay or neighboring resources. If existing scope cannot be proven, document the dedicated-namespace prerequisite. |
| AC-07 | [T7](tasks/t7.md) | Run the case matrix from the inventory against mocked permissions and workflow triggers. Record the exact cutover diff, read-only assumptions and recovery procedure. |
| AC-08 | [T8](tasks/t8.md) | Run OpenObserve-fixture contract tests for current, delayed, absent, noisy and duplicate signals, including a generation change during observation. |
| AC-09 | [T9](tasks/t9.md) | Run a synthetic failure, verify zero automatic production actions, approve one rollback, reissue the request and verify one dispatch with rollback observation. |
| AC-10 | [T10](tasks/t10.md) | Run the complete Rust/PostgreSQL and browser fixture with process restart, duplicate dispatch, wrong candidate and missing approval negative cases. |
| AC-11 | [T11](tasks/t11.md) | Validate manifests without provider writes and assert defaults and expected scope include no public database, artifact backend or worker. Assert that agent Jobs ask for no node placement, carry the agent priority class and that their egress goes through the proxy (amended 2026-12-28). |
| AC-12 | [T18](tasks/t18.md), [T12](tasks/t12.md) | Verify the empty-schema backup, restore and ordinary migration in the T18 fixture before T12. Record verified live identities and scopes, access denial, backup/restore evidence and rollback plan for the control plane. Record the installed protected workflow and target revision plus non-deploy denial evidence for the later live preflight. |
| AC-13 | [T13](tasks/t13.md) | Run the approved real denial probes without deploying an unapproved workload and record effective GitHub policy and workflow revisions. |
| AC-14 | [T19](tasks/t19.md), [T14](tasks/t14.md) | Verify the disabled-by-default admission fixture and independently confirm its installed revision in T14. Record current protected workflow revision, safe permission probes, verified scope and independently reviewed go/no-go. No application deployment. |
| AC-15 | [T15](tasks/t15.md) | Record approved candidate and scope, protected run, observed image digest and automatic post-deployment monitoring. Reconcile any uncertain provider outcome before retry. |
| AC-16 | [T16](tasks/t16.md) | Verify the acceptance report with the owner and an independent reviewer. Reconcile each event and record any remaining blocker in the tracker. |
| AC-17 | [T17](tasks/t17.md) | Record the published revisions, the smoke Job, the run, both role commits, the pull request, the merge commit, the candidate digest and the usage labels. Verify the approved attempt, wall-clock, grant and usage limits. Record every denied or failed step. No deployment. |
