# CI pipeline

## Workflows

| File | Purpose | Trigger | Jobs |
|---|---|---|---|
| `.github/workflows/ghcr-retention.yml` | Plan (and on manual `apply` from `main`, perform) the deletion of old image versions | Weekly; manual | Plan the deletions; Delete old image versions |
| `.github/workflows/images.yml` | Build the six images; publish them to GHCR by digest and write `release-manifest.json` | Image input changes (build only); pushes to `main`; manual | List the images to build; Build an image without pushing; Publish an image to GHCR; Write the release manifest |
| `.github/workflows/portal.yml` | Build and test the portal | Portal changes; pushes to `main` | Build and test the portal |
| `.github/workflows/portal-e2e.yml` | Run the portal end-to-end suites against the Rust API and the fake agent delivery | Portal, Rust crate, migration and fixture changes; pushes to `main` | Run the portal end-to-end suite (rust, agent) |
| `.github/workflows/protected-paths.yml` | Fail agent pull requests that change pipeline, deployment or guardrail files | Every pull request | Check protected paths |
| `.github/workflows/release-trigger.yml` | Start the Helios release of the published images in `infrastructure-helios` | After `Container images` succeeds for a push to `main` | Start the Helios release |
| `.github/workflows/rust.yml` | Format, lint, build, test and enforce architecture rules | Rust and related changes; pushes to `main` | Check formatting; lint with clippy; build; Test with PostgreSQL and Azurite (api, api-rework, api-delivery, api-backup, orchestrator, orchestrator-runtime, orchestrator-approval, e2e-agent, e2e-release, workspace, toolchain-image); Test release tooling; Check architecture rules |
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
node --test "deploy/tests/*.test.mjs"
```

`node --test "deploy/tests/*.test.mjs"` builds the six images with Docker (`dry_run_image_builds`). The `release-tooling` job skips that one test, because the builds do not fit its 10 minutes; the `build` job of `images.yml` builds the same images.

The eleven Rust test jobs run in parallel and each one aims to finish within five minutes. `tools/sdd/rust-test-group.sh` says what each group runs:

| Group | Tests |
|---|---|
| `api-rework`, `api-delivery`, `api-backup` | The slow test targets of `olympus-api` that the script names |
| `api` | Every other test of `olympus-api`, including unit and documentation tests |
| `orchestrator-approval` | `fixture_process_reaches_approval` of `delivery_runtime` |
| `orchestrator-runtime` | The other tests of `delivery_runtime` of `olympus-orchestrator` |
| `e2e-agent` | `agent_slice` |
| `e2e-release` | `poc_release_lifecycle` |
| `orchestrator` | Every other test of `olympus-orchestrator`, including unit and documentation tests |
| `toolchain-image` | The .NET agent image test of `olympus-runner` |
| `workspace` | All other crates, including newly added workspace members |

A new test target needs no change: it runs in `api`, `orchestrator` or `workspace`. When a job grows past five minutes, move a target of it into another group in the script. Groups that compile the same crates share a build cache, which only `main` saves. Each job starts its own disposable PostgreSQL and Azurite, reports its test results and uploads a group-specific log on failure. To run the entire suite locally, start Azurite, set `OLYMPUS_TEST_AZURITE_URL`, then run `tools/sdd/postgres-fixture.sh cargo test --workspace --locked`. To reproduce one job, pass `tools/sdd/rust-test-group.sh <group>` to the PostgreSQL fixture script.

The two `portal-e2e.yml` jobs run separately because both suites use the same ports. Each builds its fixture binaries before Playwright starts, because the web server has a start timeout. To run one locally, with Docker and Google Chrome, run `tools/sdd/postgres-fixture.sh npm --prefix portal run e2e:rust` or `... e2e:agent`, never both at once.

### Releases

Every push to `main` publishes the images of `deploy/release/images.json` and uploads the `release-manifest` artifact (90 days), which names each image by digest. New GHCR packages stay private. Retention keeps the newest ten versions and every `verified` digest of `deploy/release/deployed.json`; the schedule only plans, and deletion needs a manual run on `main` with `apply`. `apply` exits non-zero and deletes nothing from an image that has no verified rollback candidate among its listed versions, or when an entry of `deployed.json` is malformed (digest not `sha256:<64 hex>`, `verified` not a boolean); the dry run still reports.

Pushes to `main` do not share a concurrency group in `images.yml`, so every merge publishes. `olympus-migrate` refuses a backup marker that is older than 24 hours or dated more than 5 minutes in the future.

`protected-paths.yml` fails a pull request from an `olympus/` branch, or from the login in the `OLYMPUS_APP_LOGIN` repository variable, that changes a pattern of `deploy/release/protected-paths.json` or `deploy/release/guardrail-paths.json`. The job runs the script and both lists of the base commit, and the pull request copy only while the base has no script. The workflow file itself comes from the pull request. It warns only: the check is not required and `main` is unprotected.

## Add or change a job

Follow the naming rules above, use a pinned action, set a timeout, and grant only required permissions. Update this document when workflow inventory or behavior changes. Run the local checks and include command output in the pull request evidence. Workflow changes need a passing CI run on their pull request.

## Protected files and owners

The owner merges changes to `.github/`, `AGENTS.md`, `CLAUDE.md`, `tools/arch/rules.toml`, `clippy.toml`, `crates/olympus-xtask/`, `.claude/settings.json`, `docs/rust-architecture.md` and `docs/ci.md`, and to pipeline and deployment files: `deploy/`, `deployment/`, `k8s/`, `kubernetes/`, `helm/`, `terraform/`, `images/`, Dockerfiles, Compose files, `.claude/` and `.mcp.json`. CODEOWNERS requests owner review; repository settings determine whether review is mandatory. Agents may implement authorized card work within its scope.
