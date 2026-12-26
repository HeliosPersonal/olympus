# Rust conventions

## Workspace layout

The workspace has twelve crates. [Rust architecture rules](rust-architecture.md) say what each may depend on and where new code goes.

- `olympus-domain`: pure types and rules.
- `olympus-app`: use cases and port traits.
- `olympus-postgres`: PostgreSQL adapters, SQL and migrations.
- `olympus-blobstore`: artifact byte stores.
- `olympus-integrations`: adapters to external programs and services.
- `olympus-platform`: telemetry, shutdown, environment settings and the system clock.
- `olympus-testkit`: test-only harness and fixtures, used as a dev-dependency.
- `olympus-api`: the HTTP process.
- `olympus-orchestrator`: the scheduler and dispatch process.
- `olympus-runner`: the agent Job entrypoint and the `olympus-telegram` gateway binary.
- `olympus-migrate`: the schema migration binary.
- `olympus-xtask`: `cargo xtask` developer commands.

The reserved crate name is `olympus-telegram`. Keep `lib.rs` to module declarations and re-exports, and each `main.rs` thin, calling `run()`. Domain modules must not import `sqlx` or `axum`. Keep one concern per module.

## Dependencies and lints

Member manifests inherit `[lints]` and the package edition, license and publish fields from the workspace. Package names start with `olympus-`. Add external dependencies once under `[workspace.dependencies]` and inherit them, including target, build and dev dependencies; workspace member paths are allowed, but version, git and registry overrides are not.

The root manifest forbids unsafe code and warns on Rust 2018 idioms and Clippy all, unwrap_used, dbg_macro, todo, unimplemented, print_stdout and print_stderr. CI treats warnings as errors. Test exceptions and MSRV live in `clippy.toml`; `rustfmt.toml` is the formatter authority, while `.editorconfig` helps editors.

## Naming

Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/naming.html): use `snake_case` for functions, variables, modules and files, `UpperCamelCase` for types, traits and enum variants, and `SCREAMING_SNAKE_CASE` for constants. Traits have no `I` prefix and getters no `get_` prefix. Use `as_`, `to_`, and `into_` for conversions and `is_` or `has_` for booleans. Error types end in `Error`; test names are `snake_case` sentences describing behavior.

## Errors

Library code returns its own `thiserror` enum. Binaries turn errors into exit codes and log lines. Do not add `anyhow` without owner approval.

## Async and concurrency

Do not block the Tokio runtime. Spawn tasks only when an owner manages cancellation. Never hold a lock across `.await`.

## Logging

Use `tracing` with structured fields, not printing. The existing required process startup lines are explicit exceptions. Developer tools under `crates/olympus-xtask` print by design; services never do.

## Tests

Put unit tests in the source file under `#[cfg(test)]` and integration tests in `crates/<name>/tests/`. Database tests use the `OLYMPUS_TEST_DATABASE_URL` harness and fail rather than skip when it is missing.

## Unsafe, unwrap and panics

Unsafe is forbidden. Use `unwrap` only inside `#[test]` functions; helpers use `expect` with a message. Every `expect` message states the broken invariant. Do not merge `todo!` or `dbg!`.

## For C# developers

| C# | Rust |
| --- | --- |
| Directory.Packages.props | `[workspace.dependencies]` |
| Roslyn analyzers and `.editorconfig` severities | `[workspace.lints]` and `clippy.toml` |
| `dotnet format` | `cargo fmt` |
| NuGet audit | `cargo deny` and `cargo audit` |
| `*.csproj` | `Cargo.toml` |
| Solution file | `[workspace]` |
| Nullable and warnings as errors | `clippy -D warnings` |

## Review checklist

- [ ] Respect workspace boundaries, reserved names, thin entry points and one concern per module.
- [ ] Inherit package fields and lints; centralize dependencies and use the crate prefix.
- [ ] Follow the fixed lints and formatter settings.
- [ ] Follow Rust naming and behavior-based test names.
- [ ] Return typed errors and handle them at binary boundaries.
- [ ] Avoid blocking, orphaned tasks and locks across await.
- [ ] Use structured tracing and only documented print exceptions.
- [ ] Place unit and integration tests correctly; database tests must fail if unconfigured.
- [ ] Forbid unsafe, limit unwrap, explain expect invariants and remove todo and dbg.
