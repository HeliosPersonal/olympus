# Tracker — CI pipeline structure and conventions

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Check workflow conventions in the architecture check](t1.md) | `olympus` | `fixture-only` | done | [PR #68](https://github.com/HeliosPersonal/olympus/pull/68): eight workflow rules, baseline and independent review; owner merge pending. |
| T2 | [Split the CI workflow into focused, clearly named workflows](t2.md) | `olympus` | `fixture-only` | done | [PR #69](https://github.com/HeliosPersonal/olympus/pull/69); D0: 27 completed success/failure of latest 30, median 3.20 min, min 2.72, max 9.27, 3 pending (2026-12-20). [Rust run](https://github.com/HeliosPersonal/olympus/actions/runs/50651236221): format, lint, build, test success; [Portal run](https://github.com/HeliosPersonal/olympus/actions/runs/50651236181): portal success; [Supply-chain run](https://github.com/HeliosPersonal/olympus/actions/runs/50651236179): policy, advisories success; [Workflow run](https://github.com/HeliosPersonal/olympus/actions/runs/50651236216): actionlint success. |
| T3 | [Make CI output informative: test summary, annotations and failure artifacts](t3.md) | `olympus` | `fixture-only` | in_progress | |
| T4 | [Harden the supply chain and workflow security](t4.md) | `olympus` | `fixture-only` | todo | |
| T5 | [Speed up CI with scoped caches and path filters and record the effect](t5.md) | `olympus` | `fixture-only` | todo | |
| T6 | [Run the architecture and SDD checks in CI and document the pipeline and its owners](t6.md) | `olympus` | `fixture-only` | todo | |
