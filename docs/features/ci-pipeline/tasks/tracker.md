# Tracker — CI pipeline structure and conventions

| ID | Assignment | Repository | Execution | Status | Evidence / blocker |
|---|---|---|---|---|---|
| T1 | [Check workflow conventions in the architecture check](t1.md) | `olympus` | `fixture-only` | blocked | `cargo deny check` rejects serde_yaml_ng 0.10 via unsafe-libyaml (RUSTSEC-2024-0449); owner decision required. |
| T2 | [Split the CI workflow into focused, clearly named workflows](t2.md) | `olympus` | `fixture-only` | todo | |
| T3 | [Make CI output informative: test summary, annotations and failure artifacts](t3.md) | `olympus` | `fixture-only` | todo | |
| T4 | [Harden the supply chain and workflow security](t4.md) | `olympus` | `fixture-only` | todo | |
| T5 | [Speed up CI with scoped caches and path filters and record the effect](t5.md) | `olympus` | `fixture-only` | todo | |
| T6 | [Run the architecture and SDD checks in CI and document the pipeline and its owners](t6.md) | `olympus` | `fixture-only` | todo | |
