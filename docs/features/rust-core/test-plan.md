# Test plan — Rust control plane, PostgreSQL and portal foundations

All listed checks are planned. Record actual commands, results, denied cases and skipped integration checks in the tracker.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | Run cargo fmt --all -- --check, cargo build --workspace and cargo test --workspace. Run a process fixture that starts and stops the two binaries independently. |
| AC-02 | [T2](tasks/t2.md) | Run the PostgreSQL-backed postgres_schema integration suite covering fresh and upgraded databases, grants, foreign-scope denial, bounded pool configuration, and backup/restore. Record migration order and every check result. |
| AC-03 | [T3](tasks/t3.md) | Run start_run PostgreSQL integration cases for concurrent replay, conflicting revisions and rollback between run insert and queue insert. Assert new graph publication affects only future runs. |
| AC-04 | [T4](tasks/t4.md) | Run claims with two independent database connections, injected clock and killed orchestrator. Validate single active lease, reclaim, command timeout and stale-completion denial. |
| AC-05 | [T5](tasks/t5.md) | Run workflow_transitions with both join orders, a rework edge at and beyond its iteration limit, stale and duplicate receipts, terminal failure and an injected transaction rollback. Check history and queue entries are consistent after restart. |
| AC-06 | [T6](tasks/t6.md) | Run PostgreSQL restart and race cases for timer replay, duplicate signals, a signal that arrives before its wait, unknown correlation, cancel-vs-claim, expired retries and wait-slot release. |
| AC-07 | [T7](tasks/t7.md) | Run identity_boundary with fake Keycloak or OIDC fixtures for wrong issuer, audience and subject, observer mutation, cross-project read, stale session, spoofed headers and human-to-machine route calls. Live Cloudflare and Keycloak checks remain rollout work. |
| AC-08 | [T8](tasks/t8.md) | Run artifacts against a temp volume and real fixture PostgreSQL for upload, interrupted upload, stable-ID download, path traversal denial, cross-project denial, checksum mismatch and restore consistency. Record the volume recovery procedure used. |
| AC-09 | [T9](tasks/t9.md) | Run blob_compatibility using pinned test containers. Exercise round-trip download and a migration rehearsal with missing and corrupted destination objects. Confirm the deployment fixture does not select Azurite. |
| AC-10 | [T10](tasks/t10.md) | Run npm run build, the TypeScript checks introduced with the client, npm test and the focused Playwright poc-run specification against the Rust fixture. Test a reconnect and an observer denied write. |
| AC-11 | [T11](tasks/t11.md) | Run the concurrency fixture on PostgreSQL with 20 active tasks, at least two workers, and a smaller shared Job cap. Repeat with the cap set to zero and with a rolling upgrade to a fixture build that raises the execution-semantics version. Capture observed high-water mark, queue latency, restarts, duplicate counts and pool usage. |
