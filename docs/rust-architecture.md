# Rust architecture rules

Normative rules for every agent and developer who writes Rust here. [Rust conventions](rust-conventions.md) cover style and naming. This file covers where code lives and what may depend on what. The design and its reasons are in the [package SAD](features/rust-architecture/sad.md); the decisions are [ARCH-39 and ARCH-41](architecture-decisions.md).

`cargo xtask check` runs the formatter, clippy, the architecture rules below and the tests. Run it before every commit. A change that fails it is not finished, whatever the tests say. `cargo xtask arch` runs only the architecture rules and takes seconds.

## Crates

| Crate | Holds | May depend on (workspace) | Must not use |
|---|---|---|---|
| `olympus-domain` | Pure types and rules: ids, statuses, transition tables, workflow graph, validation, retry decisions, `Clock` trait | none | `sqlx`, `axum`, `tokio`, `reqwest`, `async`, files, network, environment |
| `olympus-app` | Use cases, port traits (`async` traits for storage and external systems), application errors | `olympus-domain` | `sqlx`, `axum`, `reqwest` |
| `olympus-postgres` | `sqlx` adapters that implement ports, all SQL, migrations runner, pool and role setup | `olympus-domain`, `olympus-app` | `axum` |
| `olympus-blobstore` | Artifact byte stores (Helios PVC) | `olympus-domain`, `olympus-app` | `sqlx`, `axum` |
| `olympus-integrations` | Adapters to external programs and services: `git`, the Claude Code CLI, the Kubernetes API, the agent API and the GitHub API; later the other HTTP clients of ARCH-44 | `olympus-domain`, `olympus-app` | `sqlx`, `axum` (both allowed in its tests) |
| `olympus-platform` | Process plumbing: telemetry, shutdown, settings from the environment, `SystemClock` | `olympus-domain` | `sqlx`, `axum` |
| `olympus-testkit` | Test-only: disposable database, `ManualClock`, fixtures, Azurite store, fake GitHub server | `olympus-domain`, `olympus-app`, `olympus-postgres`, `olympus-blobstore` | production use (dev-dependency only) |
| `olympus-api` | HTTP only: routes, auth middleware, request and response mapping, one error shape | `olympus-domain`, `olympus-app`, `olympus-platform`; `olympus-postgres` and `olympus-blobstore` in the composition root only (`main.rs`, `wiring.rs`) | `sqlx`, use of adapter crates anywhere else |
| `olympus-orchestrator` | Scheduler and dispatch loop calling use cases | `olympus-domain`, `olympus-app`, `olympus-platform`; `olympus-postgres` in the composition root only (`main.rs`, `wiring.rs`) | `sqlx`, `axum`, use of `olympus-postgres` anywhere else |
| `olympus-runner` | Agent Job entrypoint and the `olympus-telegram` gateway binary: their flows on ports and their composition roots | `olympus-domain`, `olympus-app`, `olympus-platform`; `olympus-integrations` in the composition root only (`main.rs`, `wiring.rs`) | `sqlx`, `axum`, `olympus-postgres` |
| `olympus-migrate` | The migration Job binary: verified-backup gate, locked migrations and the migration lint command | `olympus-domain`, `olympus-platform`; `olympus-postgres` in the composition root only (`main.rs`, `wiring.rs`) | `sqlx`, SQL outside `olympus-postgres` |
| `olympus-xtask` | `cargo xtask` developer commands | none | product crates |

`olympus-api` and `olympus-orchestrator` are composition roots: `main.rs` and `wiring.rs` build the adapters and hand them to the rest of the crate as `Arc<dyn Port>`. Dependencies point inward: adapters and binaries depend on `app`, `app` on `domain`, never the reverse. The exact external allow-list of each crate lives in `tools/arch/rules.toml`.

## Where does it go?

| I need to… | Put it in |
|---|---|
| Add a status, id, enum or a rule such as "which transitions are legal" | `olympus-domain` |
| Decide something from loaded data (retry or not, which steps unblock, is this name valid) | `olympus-domain`, as a pure function that takes data and returns a decision |
| Add a user-visible operation ("start a run", "cancel a run") | a method on a port in `olympus-app`. Add a use case only when the operation coordinates more than one port, such as artifact upload |
| Need storage from a handler or the orchestrator | the existing port of that consumer area in `olympus-app`. Add a new trait only for a new area |
| Write SQL | `olympus-postgres`, inline next to the code that runs it |
| Store bytes | `olympus-blobstore` |
| Run an external program or call an external service | `olympus-integrations` |
| Read the clock | take `&dyn Clock` or `SharedClock`. Never call `Utc::now()` outside `olympus-platform` |
| Read an environment variable | `olympus-platform` or `main.rs`, through a `from_lookup` function that tests can feed |
| Add an HTTP route | `olympus-api`: parse the request, call a use case, map the result. No SQL, no business rule |
| Return an HTTP error | the single `ApiError` type in `olympus-api`. Never build `json!({"error": …})` by hand |
| Write a test helper that needs a database | `olympus-testkit` |
| Inject a failure into a storage step for a test | `olympus-postgres`, behind `#[cfg(feature = "testing")]`. Never in a port or in `olympus-app` |

## Ports and transactions

A port groups the operations one consumer area needs (for example `StepEngine` for the dispatcher). A port method is one use-case-sized operation and, when it writes, one database transaction (for example `StepEngine::commit_result`). A handler may call a port directly; do not add a use case that only forwards. Do not expose `PgPool`, `PgConnection` or transactions in a port. The adapter loads rows, calls the pure `olympus-domain` function that decides, and writes the outcome inside its own transaction. This is the functional core and imperative shell split: decisions are testable without a database, and every atomic change stays in one adapter method.

## Rules

`cargo xtask arch` reports each violation as `<rule> <path>:<line> <message>`.

| Rule | Meaning and fix |
|---|---|
| `dep-allowlist` | A crate depends on something outside its allow-list in `tools/arch/rules.toml`. Remove the dependency or move the code to the crate that may have it. |
| `dep-unlisted-crate` | A workspace crate has no entry in `tools/arch/rules.toml`. Adding a crate is an architecture decision; ask the owner. |
| `src-no-sqlx` | `sqlx` appears outside `olympus-postgres` and `olympus-testkit`. Add a port and an adapter. |
| `src-no-axum-outside-api` | `axum` appears outside `olympus-api` and `olympus-testkit`. |
| `src-wall-clock` | `Utc::now`, `SystemTime::now` or `Instant::now` outside `olympus-platform` and `olympus-testkit`. Inject a `Clock`. |
| `src-env-read` | `std::env::var` outside `olympus-platform`, `olympus-testkit`, `main.rs` and `wiring.rs`. Take a lookup function. |
| `src-weak-error` | `Result<_, String>`, `Result<_, ()>`, `Box<dyn Error>` or `type Error = ()`, outside `olympus-testkit`. Return a `thiserror` enum. |
| `src-lint-escape` | `#[allow(…)]` of a guarded lint without a permit in `tools/arch/rules.toml` and a `// reason:` comment, outside `olympus-testkit`. |
| `src-file-size` | A source file has more than 400 code lines outside `#[cfg(test)]`. Split it by concern. |
| `src-domain-purity` | `olympus-domain` uses `async`, `.await`, `tokio`, files, network, process or environment. |
| `src-handmade-error-body` | An HTTP error body is built with `json!` outside the `ApiError` module. |
| `src-detached-spawn` | `tokio::spawn`, `std::thread::spawn` or similar outside a permitted owner and `olympus-testkit`. A task needs an owner that cancels it. |
| `src-adapter-use` | `olympus_postgres`, `olympus_blobstore` or `olympus_integrations` is named outside the adapter crates, `olympus-testkit`, `main.rs` and `wiring.rs`. Take the port as `Arc<dyn Port>` and let the composition root build the adapter. |
| `src-test-api-in-prod` | A production crate other than `olympus-postgres` exports `pub` items behind `cfg(feature = "testing")`. Test hooks live in `olympus-testkit`, behind `cfg(test)`, or in `olympus-postgres` when they fail a storage step. |
| `baseline-stale` | A baseline entry no longer matches a violation. Lower or delete it with `cargo xtask arch --shrink-baseline`. |
| `baseline-grown` | The baseline grew against `origin/main`. Fix the new violation instead. |

Clippy adds `disallowed-methods` and the lint set in the root `Cargo.toml`. A rule violation is never silenced with `#[allow]` to pass the build, except at a boundary listed as a permit in `tools/arch/rules.toml`, with a `// reason:` comment above it.

A rule violation is never silenced with `#[allow]` except at a boundary listed as a permit in `tools/arch/rules.toml`, with a reason comment.

## Baseline and protected files

`tools/arch/baseline.toml` lists existing debt as entries with a count or a limit. CI rejects a pull request that adds entries or raises a count against `origin/main`, so any card may shrink the baseline but none may grow it. The one exception is a rule that is new in the same change (it is not yet in `origin/main`'s `rules.toml` `[meta] rules`): its existing violations may be recorded once. The baseline key includes the file path, so moving debt to another file counts as growth. It has no entry for a product crate; only size limits of `olympus-xtask` remain.

These files are protected like CI workflows: only a card that names them may change them, and the owner merges the pull request.

- `tools/arch/rules.toml` (rules, allow-lists and permits)
- `clippy.toml` and the `[workspace.lints]` tables in `Cargo.toml`
- `crates/olympus-xtask/`
- `.claude/settings.json` and `.github/` (including `CODEOWNERS`)

## Reference slice

The artifact upload and read path is the reference implementation of this layout: use cases and ports in `crates/olympus-app/src/artifacts/`, PostgreSQL adapters in `crates/olympus-postgres/src/` (its `.sql` files predate ARCH-41; new SQL is inline), the PVC store in `crates/olympus-blobstore/src/`, and HTTP handlers in `crates/olympus-api/src/artifacts/`. Copy its shape for operations that coordinate more than one port.

## Checklist for a change

- [ ] The code is in the crate the placement table names.
- [ ] No new baseline entry; the baseline shrank if the change cleared debt.
- [ ] Port methods are use-case-sized and hide transactions.
- [ ] SQL is only in `olympus-postgres`; errors are typed; time and environment are injected.
- [ ] `cargo xtask check` passes and its output is in the pull request.
