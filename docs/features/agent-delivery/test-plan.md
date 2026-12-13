# Test plan — Independent agent execution and candidate verification

All listed checks are planned. Record actual commands, results, denied cases and skipped integration checks in the tracker.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | Run analyst_brief fixtures for incomplete briefs, independent role feeds, revised requirements and stale verification denial. |
| AC-02 | [T2](tasks/t2.md) | Run role_worktrees in a temp repository for concurrent edits, wrong base, role-scope rejection, worktree cleanup and checkout path escapes. Make zero writes to the user checkout. |
| AC-03 | [T3](tasks/t3.md) | Run replay fixtures for syntactically valid and malformed client output. Compare both adapters against the same immutable task and acceptance rubric. Record provider access as separately gated if real clients cannot be calibrated. |
| AC-04 | [T4](tasks/t4.md) | Render manifests and run job_boundaries against a fake cluster API. Simulate an accepted create followed by a lost response after restart and assert no duplicate Job; include cross-namespace, expired-grant and ambient-token denial fixtures. |
| AC-05 | [T5](tasks/t5.md) | Run scoped_tools with same- and cross-project grants, unauthorized environments, expired and replayed requests, spoofed browser identity and redaction assertions. Assert denied operations make zero provider calls. |
| AC-06 | [T6](tasks/t6.md) | Run tool_reconciliation against a fake Git and CI service. Kill the worker immediately after each accepted mutation, retry the same key and verify one effect. Exercise wrong revision and unresolved response denial. |
| AC-07 | [T7](tasks/t7.md) | Run paired_verification with matched and mixed commit pairs, QA test tampering, changed criteria, merge conflicts and a stale previous green run. |
| AC-08 | [T8](tasks/t8.md) | Run rework cases for each failure category, checkpoint resume, immutable prior evidence, duplicate outcome, approval-required scope change and exhausted limits. |
| AC-09 | [T9](tasks/t9.md) | Replay attributed and missing-usage fixtures from both adapters and verify budget stop, redaction, audit and deduplicated totals. |
| AC-10 | [T10](tasks/t10.md) | Run cargo test --workspace and the focused Playwright poc-agent-run specification against disposable services. Record the task, run, attempt and evidence IDs, cross-client comparison and skipped live-provider coverage. |
