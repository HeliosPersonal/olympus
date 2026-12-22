# Rust architecture rules

Normative rules for every agent and developer who writes Rust here. [Rust conventions](rust-conventions.md) cover style and naming. This file covers where code lives and what may depend on what. The design and its reasons are in the [package SAD](features/rust-architecture/sad.md); the decision is [ARCH-39](architecture-decisions.md).

`cargo xtask check` runs the formatter, clippy, the architecture rules below and the tests. Run it before every commit. A change that fails it is not finished, whatever the tests say. `cargo xtask arch` runs only the architecture rules and takes seconds.

**Status.** This is the target layout. While package `rust-architecture` is open, `olympus-core` still exists and `tools/arch/baseline.toml` lists the known debt. The baseline can only shrink. New code follows the target layout even when old code beside it does not.

## Crates

| Crate | Holds | May depend on (workspace) | Must not use |
|---|---|---|---|
| `olympus-domain` | Pure types and rules: ids, statuses, transition tables, workflow graph, validation, retry decisions, `Clock` trait | none | `sqlx`, `axum`, `tokio`, `reqwest`, `async`, files, network, environment |
| `olympus-app` | Use cases, port traits (`async` traits for storage and external systems), application errors | `olympus-domain` | `sqlx`, `axum`, `reqwest` |
| `olympus-postgres` | `sqlx` adapters that implement ports, SQL files, migrations runner, pool and role setup | `olympus-domain`, `olympus-app` | `axum` |
| `olympus-blobstore` | Artifact byte stores (Helios PVC) | `olympus-domain`, `olympus-app` | `sqlx`, `axum` |
| `olympus-platform` | Process plumbing: telemetry, shutdown, settings from the environment, `SystemClock` | `olympus-domain` | `sqlx`, `axum` |
| `olympus-testkit` | Test-only: disposable database, `ManualClock`, fixtures, Azurite store | `olympus-domain`, `olympus-app`, `olympus-postgres`, `olympus-blobstore` | production use (dev-dependency only) |
| `olympus-api` | HTTP only: routes, auth middleware, request and response mapping, one error shape | `olympus-domain`, `olympus-app`, `olympus-platform`; `olympus-postgres` and `olympus-blobstore` in the composition root only (`main.rs`, `wiring.rs`) | `sqlx`, use of adapter crates anywhere else |
| `olympus-orchestrator` | Scheduler and dispatch loop calling use cases | `olympus-domain`, `olympus-app`, `olympus-platform`; `olympus-postgres` in the composition root only (`main.rs`, `wiring.rs`) | `sqlx`, `axum`, use of `olympus-postgres` anywhere else |
| `olympus-xtask` | `cargo xtask` developer commands | none | product crates |

`olympus-api` and `olympus-orchestrator` are composition roots: `main.rs` and `wiring.rs` build the adapters and hand them to the rest of the crate as `Arc<dyn Port>`. Dependencies point inward: adapters and binaries depend on `app`, `app` on `domain`, never the reverse. The exact external allow-list of each crate lives in `tools/arch/rules.toml`.

## Where does it go?

| I need to… | Put it in |
|---|---|
| Add a status, id, enum or a rule such as "which transitions are legal" | `olympus-domain` |
| Decide something from loaded data (retry or not, which steps unblock, is this name valid) | `olympus-domain`, as a pure function that takes data and returns a decision |
| Add a user-visible operation ("start a run", "cancel a run") | `olympus-app`, as a use case |
| Need storage or an external system from a use case | a trait (port) in `olympus-app`, implemented in an adapter crate |
| Write SQL | `olympus-postgres`, in a `.sql` file under `queries/`, loaded with `include_str!` |
| Store bytes | `olympus-blobstore` |
| Read the clock | take `&dyn Clock` or `SharedClock`. Never call `Utc::now()` outside `olympus-platform` |
| Read an environment variable | `olympus-platform` or `main.rs`, through a `from_lookup` function that tests can feed |
| Add an HTTP route | `olympus-api`: parse the request, call a use case, map the result. No SQL, no business rule |
| Return an HTTP error | the single `ApiError` type in `olympus-api`. Never build `json!({"error": …})` by hand |
| Write a test helper that needs a database | `olympus-testkit` |

## Ports and transactions

A port method is one use-case-sized operation and, when it writes, one database transaction (for example `ResultCommitter::commit_result`). Do not expose `PgPool`, `PgConnection` or transactions in a port. The adapter loads rows, calls the pure `olympus-domain` function that decides, and writes the outcome inside its own transaction. This is the functional core and imperative shell split: decisions are testable without a database, and every atomic change stays in one adapter method.

## Rules

`cargo xtask arch` reports each violation as `<rule> <path>:<line> <message>`.

| Rule | Meaning and fix |
|---|---|
| `dep-allowlist` | A crate depends on something outside its allow-list in `tools/arch/rules.toml`. Remove the dependency or move the code to the crate that may have it. |
| `dep-unlisted-crate` | A workspace crate has no entry in `tools/arch/rules.toml`. Adding a crate is an architecture decision; ask the owner. |
| `src-no-sqlx` | `sqlx` appears outside `olympus-postgres` and `olympus-testkit`. Add a port and an adapter. |
| `src-no-axum-outside-api` | `axum` appears outside `olympus-api`. |
| `src-inline-sql` | A `sqlx::query*` call receives a string literal. Move the SQL to a `.sql` file and use `include_str!`. |
| `src-wall-clock` | `Utc::now`, `SystemTime::now` or `Instant::now` outside `olympus-platform` and `olympus-testkit`. Inject a `Clock`. |
| `src-env-read` | `std::env::var` outside `olympus-platform`, `main.rs` and `wiring.rs`. Take a lookup function. |
| `src-weak-error` | `Result<_, String>`, `Result<_, ()>`, `Box<dyn Error>` or `type Error = ()`. Return a `thiserror` enum. |
| `src-lint-escape` | `#[allow(…)]` of a guarded lint without a permit in `tools/arch/rules.toml` and a `// reason:` comment. |
| `src-file-size` | A source file has more than 400 code lines outside `#[cfg(test)]`. Split it by concern. |
| `src-domain-purity` | `olympus-domain` uses `async`, `.await`, `tokio`, files, network, process or environment. |
| `src-handmade-error-body` | An HTTP error body is built with `json!` outside the `ApiError` module. |
| `src-detached-spawn` | `tokio::spawn`, `std::thread::spawn` or similar outside a permitted owner. A task needs an owner that cancels it. |
| `src-adapter-use` | `olympus_postgres` or `olympus_blobstore` is named outside the adapter crates, `olympus-testkit`, `main.rs` and `wiring.rs`. The entire `olympus-core` crate is temporarily exempt until its deletion in T20; remove the exemption then. Take the port as `Arc<dyn Port>` and let the composition root build the adapter. |
| `src-test-api-in-prod` | A production crate exports `pub` items behind `cfg(feature = "testing")`. Test hooks live in `olympus-testkit` or behind `cfg(test)`. |
| `baseline-stale` | A baseline entry no longer matches a violation. Lower or delete it with `cargo xtask arch --shrink-baseline`. |
| `baseline-grown` | The baseline grew against `origin/main`. Fix the new violation instead. |

Clippy adds `disallowed-methods` and the lint set in the root `Cargo.toml`. A rule violation is never silenced with `#[allow]` to pass the build, except at a boundary listed as a permit in `tools/arch/rules.toml`, with a `// reason:` comment above it.

A rule violation is never silenced with `#[allow]` except at a boundary listed as a permit in `tools/arch/rules.toml`, with a reason comment.

## Baseline and protected files

`tools/arch/baseline.toml` lists existing debt as entries with a count or a limit. CI rejects a pull request that adds entries or raises a count against `origin/main`, so any card may shrink the baseline but none may grow it. The one exception is a rule that is new in the same change (it is not yet in `origin/main`'s `rules.toml` `[meta] rules`): its existing violations may be recorded once. The finished package deletes `olympus-core` and leaves the baseline empty.

These files are protected like CI workflows: only a card that names them may change them, and the owner merges the pull request.

- `tools/arch/rules.toml` (rules, allow-lists and permits)
- `clippy.toml` and the `[workspace.lints]` tables in `Cargo.toml`
- `crates/olympus-xtask/`
- `.claude/settings.json` and `.github/` (including `CODEOWNERS`)

## Reference slice

The artifact upload and read path is the reference implementation of this layout: use cases and ports in `crates/olympus-app/src/artifacts/`, PostgreSQL adapters in `crates/olympus-postgres/src/` with queries in `crates/olympus-postgres/queries/artifacts/`, the PVC store in `crates/olympus-blobstore/src/`, and HTTP handlers in `crates/olympus-api/src/artifacts/`. Copy its shape for new features.

## Checklist for a change

- [ ] The code is in the crate the placement table names.
- [ ] No new baseline entry; the baseline shrank if the change cleared debt.
- [ ] Port methods are use-case-sized and hide transactions.
- [ ] SQL is in a `.sql` file; errors are typed; time and environment are injected.
- [ ] `cargo xtask check` passes and its output is in the pull request.
