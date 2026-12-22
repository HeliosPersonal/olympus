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
| T9 | [Add olympus-app and olympus-blobstore and move artifact upload and read as the reference slice](t9.md) | `olympus` | `fixture-only` | done | [PR #89](https://github.com/HeliosPersonal/olympus/pull/89) — artifact use cases, PostgreSQL and PVC adapters extracted. |
| T10 | [Move storage infrastructure to olympus-postgres and the test harness to olympus-testkit](t10.md) | `olympus` | `fixture-only` | todo | |
| T11 | [Move run start, workflow revisions and project seed to use cases and adapters](t11.md) | `olympus` | `fixture-only` | todo | |
| T12 | [Move claims, queue and dispatch behind a claim port](t12.md) | `olympus` | `fixture-only` | todo | |
| T13 | [Move result commit, transitions, operations and retry behind a commit port](t13.md) | `olympus` | `fixture-only` | todo | |
| T14 | [Move signals, timers and cancel behind ports](t14.md) | `olympus` | `fixture-only` | todo | |
| T15 | [Move login, sessions and the authorization middleware behind identity ports](t15.md) | `olympus` | `fixture-only` | todo | |
| T16 | [Move members, grants, read models and machine routes behind ports](t16.md) | `olympus` | `fixture-only` | todo | |
| T17 | [Give the API one error shape and one error type](t17.md) | `olympus` | `fixture-only` | todo | |
| T18 | [Replace weak error types and create olympus-platform and the composition roots](t18.md) | `olympus` | `fixture-only` | todo | |
| T19 | [Remove test hooks from production crates](t19.md) | `olympus` | `fixture-only` | todo | |
| T20 | [Delete olympus-core, rewrite test imports and empty the baseline](t20.md) | `olympus` | `fixture-only` | todo | |
| T21 | [Finish the conventions and the agent contract](t21.md) | `olympus` | `fixture-only` | todo | |
| T22 | [Move artifact validation and claim configuration into olympus-domain](t22.md) | `olympus` | `fixture-only` | done | [PR #85](https://github.com/HeliosPersonal/olympus/pull/85) — artifact and claim extraction verified; independent review approved. |
| T23 | [Move shared workflow values and retry decisions into olympus-domain](t23.md) | `olympus` | `fixture-only` | done | [PR #87](https://github.com/HeliosPersonal/olympus/pull/87) — shared values and retry extracted; receipts/transitions cycle remains for T24. |
| T24 | [Extract phased workflow settlement decisions](t24.md) | `olympus` | `fixture-only` | done | [PR #88](https://github.com/HeliosPersonal/olympus/pull/88) — pure settlement extracted; receipts/transitions cycle deferred to T13. |
| T25 | [Extract exact source finding and item spans](t25.md) | `olympus` | `fixture-only` | done | [PR #86](https://github.com/HeliosPersonal/olympus/pull/86) — source span extraction verified and reviewed; owner merges protected changes. |
| T26 | [Scan immutable trees and validate source context](t26.md) | `olympus` | `fixture-only` | todo | Requires T25; preparation and audit pending; owner merges. |
| T27 | [Verify relocation of count-based source findings](t27.md) | `olympus` | `fixture-only` | todo | Requires T26; preparation and audit pending; owner merges. |
