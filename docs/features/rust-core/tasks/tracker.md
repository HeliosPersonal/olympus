# Tracker — Rust control plane, PostgreSQL and portal foundations

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Bootstrap the Rust workspace and its two process entry points](t1.md) | `olympus` | `fixture-only` | done | [PR 25](https://github.com/HeliosPersonal/olympus/pull/25): Rust workspace with API and orchestrator processes, 32 tests with 0 ignored, CI and disposable PostgreSQL; chrono, rsa and libsqlite3-sys advisories ignored by owner decision until 2027-03-17 |
| T16 | [Set Rust conventions and enforce them in the build](t16.md) | `olympus` | `fixture-only` | done | [PR #36](https://github.com/HeliosPersonal/olympus/pull/36): Rust conventions documented and enforced; verification and review passed. |
| T2 | [Create the PostgreSQL execution schema and verify isolated restore](t2.md) | `olympus` | `fixture-only` | done | [PR #38](https://github.com/HeliosPersonal/olympus/pull/38): schema, isolated restore and audit verified; owner approved CDLA and must merge protected CI change. |
| T3 | [Create and enqueue a pinned run in one transaction](t3.md) | `olympus` | `fixture-only` | done | [PR #41](https://github.com/HeliosPersonal/olympus/pull/41): pinned run creation, replay and rollback verified. |
| T4 | [Claim ready steps with recoverable fenced leases](t4.md) | `olympus` | `fixture-only` | done | [PR #44](https://github.com/HeliosPersonal/olympus/pull/44): fenced claims, recovery and crash tests verified. |
| T5 | [Commit results and unblock dependent steps atomically](t5.md) | `olympus` | `fixture-only` | done | [PR #45](https://github.com/HeliosPersonal/olympus/pull/45): atomic settlement, rework and dispatcher verified. |
| T6 | [Persist timers, waits, external signals and bounded cancellation](t6.md) | `olympus` | `fixture-only` | done | [#46](https://github.com/HeliosPersonal/olympus/pull/46): durable waits, signals, timers and bounded cancellation; PostgreSQL acceptance 32/32 × 3, independent review clean. |
| T7 | [Authorize Keycloak sessions and enforce the portal boundary](t7.md) | `olympus` | `fixture-only` | done | [PR #52](https://github.com/HeliosPersonal/olympus/pull/52): identity boundary verified with 256 workspace tests; live rollout held for owner verification. |
| T8 | [Seal scoped artifact uploads to the Helios PVC](t8.md) | `olympus` | `fixture-only` | done | [PR #53](https://github.com/HeliosPersonal/olympus/pull/53): artifact uploads sealed on the PVC store; 310 workspace tests pass, backup and restore proven (5 rows, 0 mismatches). |
| T9 | [Prove Azure Blob compatibility without storing PoC artifacts in Azurite](t9.md) | `olympus` | `fixture-only` | done | [PR #56](https://github.com/HeliosPersonal/olympus/pull/56): 11/11 `blob_compatibility` pass on Azurite 3.35.0, workspace 321 passed, 0 ignored |
| T10 | [Connect the existing portal task flow to a typed Rust API client](t10.md) | `olympus` | `fixture-only` | done | [PR #57](https://github.com/HeliosPersonal/olympus/pull/57): rust e2e 16/16 (5 runs), `portal_reads` 10/10, workspace 331 passed, 0 ignored |
| T11 | [Measure 20 active tasks, the shared Job cap and an in-flight upgrade](t11.md) | `olympus` | `fixture-only` | done | [PR #104](https://github.com/HeliosPersonal/olympus/pull/104): Agent job cap, held runs and queue load measured; `cargo xtask check` 621 passed, 0 failed; review approved. |
| T12 | [Create, prioritise and control tasks](t12.md) | `olympus` | `fixture-only` | in_progress | PR A (rules, storage, use cases) reviewed; PR B (HTTP, portal) follows. |
| T13 | [Build, version and migrate Olympus safely](t13.md) | `olympus` | `fixture-only` | todo | |
| T14 | [Monitor, back up and clean up Olympus](t14.md) | `olympus` | `fixture-only` | todo | |
| T15 | [Show the live run on its workflow graph](t15.md) | `olympus` | `fixture-only` | todo | |
