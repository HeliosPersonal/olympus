# Tracker — Rust architecture and AI-drift guardrails

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Create the xtask crate and the single `cargo xtask check` command](t1.md) | `olympus` | `fixture-only` | done | [PR #61](https://github.com/HeliosPersonal/olympus/pull/61) — xtask checks and fixture-backed tests passed; owner merge required. |
| T2 | [Enforce the crate dependency matrix with a shrink-only baseline](t2.md) | `olympus` | `fixture-only` | done | [PR #62](https://github.com/HeliosPersonal/olympus/pull/62) — dependency matrix and baseline verified; owner merge required. |
| T3 | [Scan sources for layering, SQL, clock, environment, error and lint-escape rules](t3.md) | `olympus` | `fixture-only` | done | [PR #63](https://github.com/HeliosPersonal/olympus/pull/63) — source rules and fixtures verified; owner merge required. |
| T4 | [Scan sources for size, purity, error-body, spawn and test-API rules](t4.md) | `olympus` | `fixture-only` | done | [PR #64](https://github.com/HeliosPersonal/olympus/pull/64) — source hygiene rules verified; owner merge required. |
| T5 | [Harden clippy with disallowed calls and stricter async and panic lints](t5.md) | `olympus` | `fixture-only` | done | [PR #65](https://github.com/HeliosPersonal/olympus/pull/65) — Clippy bans and fixture-backed tests verified; owner merge required. |
| T6 | [Tell agents to use the architecture check and report violations at edit time](t6.md) | `olympus` | `fixture-only` | done | [PR #66](https://github.com/HeliosPersonal/olympus/pull/66) — architecture instructions, hook and checks verified; owner merge required. |
| T7 | [Create olympus-domain with sqlx-free ids, statuses, actors and the clock trait](t7.md) | `olympus` | `fixture-only` | done | [PR #83](https://github.com/HeliosPersonal/olympus/pull/83) — SQLx-free domain types and persistence mappings verified; independent review approved. |
| T8 | [Move graph, validation and request keys into olympus-domain](t8.md) | `olympus` | `fixture-only` | done | [PR #84](https://github.com/HeliosPersonal/olympus/pull/84) — graph, validation and request-key extraction verified; independent review approved. |
| T22 | [Move artifact validation and claim configuration into olympus-domain](t22.md) | `olympus` | `fixture-only` | done | [PR #85](https://github.com/HeliosPersonal/olympus/pull/85) — artifact and claim extraction verified; independent review approved. |
| T23 | [Move shared workflow values and retry decisions into olympus-domain](t23.md) | `olympus` | `fixture-only` | done | [PR #87](https://github.com/HeliosPersonal/olympus/pull/87) — shared values and retry extracted; receipts/transitions cycle remains for T24. |
| T24 | [Extract phased workflow settlement decisions](t24.md) | `olympus` | `fixture-only` | done | [PR #88](https://github.com/HeliosPersonal/olympus/pull/88) — pure settlement extracted; receipts/transitions cycle deferred to T13. |
| T25 | [Extract exact source finding and item spans](t25.md) | `olympus` | `fixture-only` | done | [PR #86](https://github.com/HeliosPersonal/olympus/pull/86) — source span extraction verified and reviewed; owner merges protected changes. The code was removed under ARCH-41: nothing used it. |
| T9 | [Add olympus-app and olympus-blobstore and move artifact upload and read as the reference slice](t9.md) | `olympus` | `fixture-only` | done | [PR #89](https://github.com/HeliosPersonal/olympus/pull/89) — artifact use cases, PostgreSQL and PVC adapters extracted. |
| T10 | [Move storage infrastructure to olympus-postgres and the test harness to olympus-testkit](t10.md) | `olympus` | `fixture-only` | done | [PR #92](https://github.com/HeliosPersonal/olympus/pull/92) — storage and harness moved, upload failpoint out of the port; 565 tests passed; independent review approved. |
| T11 | [Move the workflow SQL modules to olympus-postgres unchanged](t11.md) | `olympus` | `fixture-only` | done | [PR #93](https://github.com/HeliosPersonal/olympus/pull/93) — workflow SQL moved to olympus-postgres, receipts/transitions cycle removed; 565 tests passed; independent review approved. |
| T12 | [Run the orchestrator on ports](t12.md) | `olympus` | `fixture-only` | done | [PR #94](https://github.com/HeliosPersonal/olympus/pull/94) — orchestrator runs on three ports; 568 tests passed; independent review approved. |
| T17 | [Give the API one error type](t17.md) | `olympus` | `fixture-only` | in_progress | |
| T15 | [Move login, sessions and the authorization middleware behind one identity port](t15.md) | `olympus` | `fixture-only` | todo | |
| T16 | [Move the remaining API SQL behind ports](t16.md) | `olympus` | `fixture-only` | todo | |
| T18 | [Create olympus-platform and replace the weak error types](t18.md) | `olympus` | `fixture-only` | todo | |
| T21 | [Delete olympus-core and finish the documents](t21.md) | `olympus` | `fixture-only` | todo | |

T13, T14, T19, T20, T26 and T27 were dropped on 2026-12-22 (ARCH-41) and their ids are not reused. T11 and T12 cover T13 and the orchestrator part of T14, T16 the API part of T14, T10 and T11 cover T19, and T21 covers T20. T26 and T27 (baseline relocation proof) have no replacement because the remaining moves leave `olympus-core`.
