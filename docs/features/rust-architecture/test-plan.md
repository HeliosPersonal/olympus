# Test plan — Rust architecture and AI-drift guardrails

All cards of this package are done; results are recorded in the [tracker](tasks/tracker.md). Record actual commands, results and skipped integration checks in the tracker. Every card also runs the standard Rust set (fmt, clippy `-D warnings`, build, `cargo xtask arch`, `tools/sdd/postgres-fixture.sh cargo test --workspace`).

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | CLI tests for `help`, unknown subcommand (exit 2), `arch` exit 0, step order of `check`, and the violation format. |
| AC-02 | [T2](tasks/t2.md) | Dependency fixtures: allowed set, forbidden `sqlx` in domain, unlisted crate, legacy crate with a new dependency, stale and grown baseline, and the real workspace against its committed baseline. |
| AC-03 | [T3](tasks/t3.md), [T4](tasks/t4.md) | One failing and one passing fixture per source rule, `cfg(test)` skipping, unparsable input, size limits that only shrink, and the real workspace against its baseline in under 5 seconds. |
| AC-04 | [T5](tasks/t5.md) | `clippy.toml` content test and a negative check that a banned call fails `cargo clippy -D warnings`. |
| AC-05 | [T6](tasks/t6.md) | The updated resolver test, `agents_md_points_to_the_architecture_rules`, the hook tests (markdown ignored, Rust edits reported without blocking) and the whole `node --test tools/sdd/task-route.test.js` file. |
| AC-06 | [T7](tasks/t7.md), [T8](tasks/t8.md) | Domain unit tables for conversions, transitions, retry decisions and settlement; the T2 rule shows `olympus-domain` has no forbidden dependency; existing graph, retry and status tests pass. |
| AC-07 | [T9](tasks/t9.md) | Use-case tests against in-memory fakes; the 41 unchanged artifact integration tests on PostgreSQL. |
| AC-08 | [T10](tasks/t10.md) | `database_required` still fails without `OLYMPUS_TEST_DATABASE_URL`; schema, restore and blob-compatibility suites pass. |
| AC-09 | [T11](tasks/t11.md), [T12](tasks/t12.md) | Unchanged start-run, claims, workflow-transition and wait-and-cancel suites (rollback, fencing, both join orders, restart races); fake-port tests for the dispatcher retry loop. |
| AC-10 | [T17](tasks/t17.md), [T15](tasks/t15.md), [T16](tasks/t16.md) | Unchanged `identity_boundary`, `portal_reads`, `start_run_route` and `artifacts` suites; a table test that every `ApiError` constructor yields today's body. |
| AC-11 | [T18](tasks/t18.md) | Unchanged config, telemetry and process tests; display text of the new error enums equals today's log text. |
| AC-12 | [T10](tasks/t10.md), [T11](tasks/t11.md) | Existing injected-failure tests keep their assertions; `olympus-app` names no failpoint; `src-test-api-in-prod` has no baseline entry. |
| AC-13 | [T21](tasks/t21.md) | `baseline_has_no_product_entries`, `olympus_core_is_gone`, the conventions headings test and the SDD node tests. |
