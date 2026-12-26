# Test plan — Platform foundation and OpenObserve

All cards of this package are done; results are recorded in the [tracker](tasks/tracker.md). Record actual commands, results, denied cases and skipped integration checks in the tracker.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | A pinned dependency matrix and source audit reproduce the production-only route without a standing staging target; no live writes. |
| AC-02 | [T2](tasks/t2.md) | Terraform formatting and backend-free validation, target render, and synthetic cross-project and approval denial assertions. |
| AC-03 | [T3](tasks/t3.md) | Diff rendered revisions, verify restoration of the previous route, and record independently reviewed scope and risks. |
| AC-04 | [T4](tasks/t4.md) | Reviewed read-only baseline with owner, scope, timestamp, held unknowns and explicit CPU, RAM, PVC and ingest criteria. |
| AC-05 | [T5](tasks/t5.md) | Backend-free Terraform validation, pinned Helm render and isolated backup/restore test. |
| AC-06 | [T6](tasks/t6.md) | Pinned Alloy validation and synthetic trace correlation, retention, fault and foreign-scope checks. |
| AC-07 | [T7](tasks/t7.md) | Owner-authorized parity report, authenticated queries, restore evidence and synthetic loss of the Helios node. |
| AC-08 | [T8](tasks/t8.md) | Authoritative firing/recovery evidence and approved fallback revision. This card does not deploy any application. |
| AC-09 | [T9](tasks/t9.md) | Cutoff, completed coverage, verified policy reconciliation and retirement authorization recorded. |
| AC-10 | [T10](tasks/t10.md) | Ingress and network policy tests, Cloudflare Access application, anonymous requests never reach OpenObserve (302 or 403, checks C1 and C2), gRPC stays private (C4, C5), owner sign-in works (C3), no regression (C6), no alternate external path (C7). |
