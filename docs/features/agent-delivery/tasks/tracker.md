# Tracker — Independent agent execution and candidate verification

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Prepare a context pack and an immutable analyst brief](t1.md) | `olympus` | `fixture-only` | done | [PR 113](https://github.com/HeliosPersonal/olympus/pull/113): context pack and immutable brief revisions; gate 750 passed, arch 0 |
| T2 | [Pin separate worktrees and role-owned revisions](t2.md) | `olympus` | `fixture-only` | done | [PR 114](https://github.com/HeliosPersonal/olympus/pull/114): pinned role worktrees, scope rules, bundle import; gate 807 passed, arch 0 |
| T3 | [Validate one scoped task packet and result contract for the agent runtime](t3.md) | `olympus` | `fixture-only` | done | [PR 115](https://github.com/HeliosPersonal/olympus/pull/115): agent contract, Claude Code adapter, Job entrypoint and image; gate 864 passed, arch 0 |
| T4 | [Render an isolated Kubernetes agent Job from a scoped grant](t4.md) | `olympus` | `fixture-only` | done | [PR 116](https://github.com/HeliosPersonal/olympus/pull/116): isolated Jobs, grants, accounts, reaper and input route; gate 905 passed, arch 0; live probes not exercised |
| T5 | [Authorize named Git, PR and CI tools per role and project](t5.md) | `olympus` | `fixture-only` | done | [PR 117](https://github.com/HeliosPersonal/olympus/pull/117): scoped push, pull request and CI tools through the GitHub App; gate 951 passed, arch 0; live GitHub not exercised |
| T6 | [Reconcile scoped branch, PR and CI operations after a lost response](t6.md) | `olympus` | `fixture-only` | done | [PR 118](https://github.com/HeliosPersonal/olympus/pull/118): reserved operations, recovery from GitHub state and the tool worker; gate 991 passed, arch 0; live GitHub not exercised |
| T7 | [Verify the exact Developer and QA commit pair](t7.md) | `olympus` | `fixture-only` | done | [PR 119](https://github.com/HeliosPersonal/olympus/pull/119): exact pair composition, verdicts and publish; gate 1036 passed, arch 0; live push and real check runner not exercised |
| T8 | [Return failed verification to the responsible role with retained evidence](t8.md) | `olympus` | `fixture-only` | done | A: [PR 120](https://github.com/HeliosPersonal/olympus/pull/120), engine limits, delivery graph and rules; gate 1050 passed, arch 0. B: [PR 122](https://github.com/HeliosPersonal/olympus/pull/122), agent steps as Jobs with validated results; gate 1095 passed, arch 0. C: [PR 123](https://github.com/HeliosPersonal/olympus/pull/123), gates, rework, publication and CI; gate 1133 passed, arch 0 |
| T9 | [Account for provider accounts, quotas, usage and budget outcomes](t9.md) | `olympus` | `fixture-only` | in_progress | A: [PR 121](https://github.com/HeliosPersonal/olympus/pull/121), provider accounts, prices and quota parking; gate 1073 passed, arch 0 |
| T10 | [Exercise a browser-closed task through independent agent verification](t10.md) | `olympus` | `fixture-only` | todo | |
| T11 | [Dispatch the approved release workflow through the GitHub App](t11.md) | `olympus` | `fixture-only` | todo | |
| T12 | [Merge the verified pull request and prepare the release candidate](t12.md) | `olympus` | `fixture-only` | todo | |
| T13 | [Build project toolchain images and run paired checks in a Job](t13.md) | `olympus` | `fixture-only` | todo | |
| T14 | [Compose the live delivery runtime](t14.md) | `olympus` | `fixture-only` | todo | |
