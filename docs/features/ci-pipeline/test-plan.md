# Test plan — CI pipeline structure and conventions

A workflow change is proven only by a run. Every card records the link to its pull request's CI run and the status of every job in the tracker. Local checks: the Rust set, `cargo xtask arch`, `actionlint .github/workflows/*.yml` and, for the supply-chain card, `zizmor --min-severity medium .github/workflows`.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | Failing and passing fixture per workflow rule, path and line position, invalid YAML, the real workflows against the committed baseline. |
| AC-02 | [T2](tasks/t2.md) | Empty `ci-*` baseline, `workflows_keep_the_required_checks`, `actionlint`, and all eight jobs green on the pull request with the names in the card. |
| AC-03 | [T3](tasks/t3.md) | `test-summary` fixtures (table, totals, exit codes for failed, ignored and empty input), workflow shape test, and a scratch-branch failure showing the artifact and the annotation. |
| AC-04 | [T4](tasks/t4.md) | Ignore-list equality test, pin and schedule test, Dependabot test, local `cargo deny check`, `cargo audit --deny warnings`, `zizmor` and `actionlint`. |
| AC-05 | [T5](tasks/t5.md) | Path and cache tests, recorded run times D0 and D1, a docs-only scratch branch running no Rust or portal job. |
| AC-06 | [T6](tasks/t6.md) | CI, docs, owners and template tests, the SDD node tests, and the two new jobs green on the pull request. |
