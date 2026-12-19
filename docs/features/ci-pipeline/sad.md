---
status: Draft
authority: ARCH-40
---

# Architecture — CI pipeline structure and conventions

## 1. Introduction and goals

A pipeline that a person can read at a glance, that fails fast with a useful message, and whose conventions fail the build when an agent breaks them.

## 2. Constraints

GitHub Actions only; every action pinned by commit SHA; no new secrets; no branch protection (ARCH-36); the PostgreSQL fixture needs Docker on the runner; Node 24 for the portal.

## 3. Solution strategy

| Decision | Choice | Reason |
|---|---|---|
| Layout | One workflow file per concern (`rust`, `portal`, `supply-chain`, `workflows`, `sdd`) | Path filters and badges per concern, short files |
| Jobs in Rust | `format`, `lint`, `build`, `test`, `architecture` run in parallel | A failure names its cause; the slow `test` does not hide a formatting error |
| Build job | Keep `cargo build --workspace` | It compiles without the dev-dependency feature `testing`, which `cargo test` unifies on |
| Conventions | `cargo xtask arch` reads the workflows | The same engine, baseline and ratchet as the Rust rules; no second tool |
| External linters | `actionlint` (syntax) and `zizmor` (security) in CI | Maintained tools for what a custom rule should not re-implement |
| Output | Job summaries and failure artifacts | The cause is on the run page, not in a scroll of logs |
| Filters | `paths` on pull requests only; `main` runs everything | Fast review loop without losing a post-merge safety net |
| Ownership | `CODEOWNERS`, pull-request template, `docs/ci.md` | Protected files and evidence fields are visible where the work happens |

## 4. Building blocks

```mermaid
flowchart LR
  pr[pull request] --> rust[rust.yml: format, lint, build, test, architecture]
  pr --> portal[portal.yml]
  pr --> supply[supply-chain.yml: policy, advisories]
  pr --> wf[workflows.yml: actionlint, zizmor]
  pr --> sdd[sdd.yml: task routing]
  cron[weekly schedule] --> supply
  rust --> xtask[cargo xtask arch and test-summary]
```

## 5. Risks

| Risk | Mitigation |
|---|---|
| A path filter hides a check that guards a file it does not name | The test `pull_request_paths_cover_their_workflow_inputs` pins the lists; `main` is unfiltered |
| A split loses a check | The coverage map and `workflows_keep_the_required_checks` in card T2 |
| An agent weakens a convention | `rules.toml` and `.github/` are protected; the owner merges; the baseline cannot grow |
| A pinned tool version goes stale | Dependabot updates `install-action` pins; the weekly audit still runs |
