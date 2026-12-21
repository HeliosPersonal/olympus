# CI pipeline

## Workflows

| File | Purpose | Trigger | Jobs |
|---|---|---|---|
| `.github/workflows/portal.yml` | Build and test the portal | Portal changes; pushes to `main` | Build and test the portal |
| `.github/workflows/rust.yml` | Format, lint, build, test and enforce architecture rules | Rust and related changes; pushes to `main` | Check formatting; lint with clippy; build; test; Check architecture rules |
| `.github/workflows/sdd.yml` | Test SDD tooling and task routing | SDD tools/docs changes; pushes to `main` | Test task routing and card manifests |
| `.github/workflows/supply-chain.yml` | Check dependency policy and advisories | Dependency changes; schedule; manual; pushes to `main` | Check dependency policy; Audit security advisories |
| `.github/workflows/workflows.yml` | Lint and audit workflow files | Workflow changes; pushes to `main` | Lint workflow files; Audit workflows with zizmor |

## Naming rules

Workflow and job names describe their checks. Jobs and steps have explicit names. Jobs set timeouts. Workflows grant minimum permissions. Actions use full commit SHA pins with version comments. Workflows use concurrency groups and cancel superseded pull request runs. Checkout disables persisted credentials. These are enforced by the architecture check.

## Run the checks locally

```sh
cargo xtask check
actionlint .github/workflows/*.yml
node --test tools/sdd/task-route.test.js
```

## Add or change a job

Follow the naming rules above, use a pinned action, set a timeout, and grant only required permissions. Update this document when workflow inventory or behavior changes. Run the local checks and include command output in the pull request evidence. Workflow changes need a passing CI run on their pull request.

## Protected files and owners

The owner merges changes to `.github/`, `AGENTS.md`, `CLAUDE.md`, `tools/arch/rules.toml`, `clippy.toml`, `crates/olympus-xtask/`, `.claude/settings.json`, `docs/rust-architecture.md` and `docs/ci.md`. CODEOWNERS requests owner review; repository settings determine whether review is mandatory. Agents may implement authorized card work within its scope.
