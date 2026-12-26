# Tracker — Constant Learning production-only proof

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Inventory Constant Learning production bindings and alternate release paths](t1.md) | `olympus` | `metadata-only` | done | [olympus#108](https://github.com/HeliosPersonal/olympus/pull/108): production inventory and denial matrix published at pinned revisions; the owner ruled that entry points E12 to E18 must be closed (E15 and E18 by T13, the rest by T14); live cluster and GitHub claims remain `needs scoped authority evidence`. |
| T2 | [Separate candidate build from production on Constant Learning CI](t2.md) | `constant-learning` | `fixture-only` | done | [constant-learning#11](https://github.com/HeliosPersonal/constant-learning/pull/11): separate candidate build with no production credential; publish and evidence only on `main` and without candidate source; the workflow has not run on GitHub yet. |
| T3 | [Smoke-test the exact built image in a disposable fixture](t3.md) | `constant-learning` | `fixture-only` | done | [constant-learning#12](https://github.com/HeliosPersonal/constant-learning/pull/12): exact-digest smoke job; 121 tools tests OK, real Docker exercise passed; three low findings left as follow-ups. |
| T4 | [Attach authenticated CI and QA evidence to the release candidate](t4.md) | `olympus` | `fixture-only` | done | [PR #149](https://github.com/HeliosPersonal/olympus/pull/149): release candidate evidence; gate passed with 0 failed; review approved. |
| T5 | [Require an explicit approval bound to the exact production candidate](t5.md) | `olympus` | `fixture-only` | done | [PR #150](https://github.com/HeliosPersonal/olympus/pull/150): exact-candidate approval and one-time deploy; 1489 passed, 0 failed; review approved. |
| T6 | [Render a protected Helios deploy route for the approved digest](t6.md) | `helios` | `fixture-only` | done | [infrastructure-helios#58](https://github.com/HeliosPersonal/infrastructure-helios/pull/58): guarded dispatch-only deploy route; 61 release tests OK; review approved; nothing live ran. |
| T7 | [Rehearse the legacy Constant Learning bypass shutdown](t7.md) | `constant-learning` | `fixture-only` | done | [constant-learning#13](https://github.com/HeliosPersonal/constant-learning/pull/13): unapplied cutover patch and runbook; production environment has required_reviewers; review approved after fixes; the ordinary release after merge succeeded. |
| T8 | [Correlate post-release telemetry with the deployed generation](t8.md) | `olympus` | `fixture-only` | done | [PR #155](https://github.com/HeliosPersonal/olympus/pull/155): post-release observation; gate passed; review approved; no live OpenObserve. |
| T9 | [Prepare owner-approved rollback and prove repeat-safe dispatch](t9.md) | `olympus` | `fixture-only` | done | [PR #157](https://github.com/HeliosPersonal/olympus/pull/157): owner-approved rollback proposals; gate passed; review approved. |
| T10 | [Prove the browser-closed production-only lifecycle in a fixture](t10.md) | `olympus` | `fixture-only` | done | [PR #158](https://github.com/HeliosPersonal/olympus/pull/158): fixture lifecycle proof; 1634 passed, e2e 101 passed. |
| T11 | [Render the PoC deployment and private service boundaries](t11.md) | `helios` | `fixture-only` | todo | |
| T12 | [Enable the authorized production PoC control plane](t12.md) | `helios` | `owner-gated-production` | todo | |
| T13 | [Authorize and apply closure of the legacy production paths](t13.md) | `constant-learning` | `owner-gated-production` | todo | |
| T14 | [Verify live production isolation and protected delivery readiness](t14.md) | `helios` | `owner-gated-production` | todo | |
| T17 | [Seed the live runtime and run the first live agent task](t17.md) | `olympus` | `owner-gated-production` | todo | |
| T15 | [Deploy the separately approved Constant Learning digest](t15.md) | `helios` | `owner-gated-production` | todo | |
| T16 | [Close the production-only proof with audit and monitoring evidence](t16.md) | `olympus` | `metadata-only` | todo | |
