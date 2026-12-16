# Tracker — Platform foundation and OpenObserve

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Reconcile production-only topology against repository evidence](t1.md) | `olympus` | `metadata-only` | done | Result recorded in docs/foundation/topology-reconciliation.md: 16 live holds recorded; read-only live checks on 2026-12-16 closed 12 and narrowed 4 (HOLD-02, 08, 09, 15); legacy bypass (ARCH-09) still open. [PR 1](https://github.com/HeliosPersonal/olympus/pull/1). |
| T2 | [Render the protected Constant Learning target and denied scopes](t2.md) | `helios` | `fixture-only` | done | [infrastructure-helios#8](https://github.com/HeliosPersonal/infrastructure-helios/pull/8): descriptor, scoped RBAC render and approval gate, 41 tests OK; in-place scope unprovable by design, so T3 takes the dedicated-namespace path unless the denial proof says otherwise; local `terraform validate` blocked by missing gitignored certs, CI `validate` passed |
| T3 | [Rehearse routing and rollback without a live infrastructure move](t3.md) | `helios` | `fixture-only` | done | [infrastructure-helios#9](https://github.com/HeliosPersonal/infrastructure-helios/pull/9): 81 tests OK, 0 skips; switch, rollback, plan guard and backend identity rehearsed on fixtures; in-place scope unprovable, so the first live release needs the dedicated namespace (ARCH-13); reviewer APPROVE. |
| T4 | [Baseline telemetry coverage and single-node capacity](t4.md) | `olympus` | `metadata-only` | done | [olympus#18](https://github.com/HeliosPersonal/olympus/pull/18): baseline in docs/foundation/openobserve-baseline.md: headroom OK (CPU requests 55.8% and memory 28.9% with OpenObserve, disk 37%), defaults kept, 6 held unknowns (U-01 blocks T6, U-02 blocks T5); owner confirmed criteria in chat; reviewer findings fixed; card verification allows 0 for maxUnexplainedMismatches. |
| T5 | [Render OpenObserve and prove restore of new telemetry](t5.md) | `helios` | `fixture-only` | in_progress | |
| T6 | [Prove isolated Alloy fan-out and alert continuity](t6.md) | `helios` | `fixture-only` | todo | |
| T7 | [Qualify OpenObserve with authorized non-production telemetry](t7.md) | `helios` | `owner-gated-staging` | todo | |
| T8 | [Shift production telemetry and paging after explicit approval](t8.md) | `helios` | `owner-gated-production` | todo | |
| T9 | [Retire old exporters after the verified overlap](t9.md) | `helios` | `owner-gated-production` | todo | |
