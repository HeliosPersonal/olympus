# Tracker — Owner decision inbox and Telegram control

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Derive the decision inbox from waiting steps](t1.md) | `olympus` | `fixture-only` | done | [PR 132](https://github.com/HeliosPersonal/olympus/pull/132), derived decision inbox view, API and portal screen; `cargo xtask check` 1197 passed, arch 0; Playwright `rust` project 57 passed (12 `decision-inbox` cases), run locally, CI does not run it; fixtures only |
| T2 | [Bind and revoke the owner's Telegram identity](t2.md) | `olympus` | `fixture-only` | done | [PR 139](https://github.com/HeliosPersonal/olympus/pull/139): Telegram binding, oc1 credential and portal screen; 1216 tests passed |
| T3 | [Run the polling gateway with outbox delivery](t3.md) | `olympus` | `fixture-only` | done | [PR 140](https://github.com/HeliosPersonal/olympus/pull/140): outbox, gateway and review fixes; CI ran the full gate |
| T4 | [Answer read and risk-reducing commands](t4.md) | `olympus` | `fixture-only` | done | [PR 142](https://github.com/HeliosPersonal/olympus/pull/142): bot commands, preferences, digest; 1300 tests passed |
| T5 | [Apply process-control actions with single-use tokens](t5.md) | `olympus` | `fixture-only` | done | [PR 143](https://github.com/HeliosPersonal/olympus/pull/143): run controls and provenance; 1314 tests passed |
| T6 | [Link production and rollback decisions to the portal](t6.md) | `olympus` | `fixture-only` | done | Production decisions link to the portal approval page; 1502 passed, 0 failed; review approved. Rollback facts and link move to constant-learning-poc T9, so AC-06 is partly met; message facts are not refreshed after sending. |
| T7 | [Steer a browser-closed run only from Telegram](t7.md) | `olympus` | `fixture-only` | done | [PR 144](https://github.com/HeliosPersonal/olympus/pull/144): end-to-end test and evidence; 1315 tests passed |
| T8 | [Enable the owner bot in production](t8.md) | `helios` | `owner-gated-production` | todo | Ready after independent DOR-01–11 audit. Waits for PoC T17 and owner approval of the Telegram activation. |
