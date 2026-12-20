---
status: Draft
authority: ARCH-39
---

# Architecture — Rust architecture and AI-drift guardrails

## 1. Introduction and goals

Make the layering of the Rust workspace a property of the build instead of a convention. Agents write most of the code, so a rule that no tool checks does not exist for them. The goals are, in order: (1) rules that fail the build, (2) a structure that keeps decisions testable without a database, (3) no change in behavior.

## 2. Constraints

Rust 1.90, edition 2024, Cargo workspace, `sqlx` with PostgreSQL, Axum and Tokio, `#[async_trait]` for dyn-compatible async ports. Card work uses only `haiku` and `sonnet` ([task routing](../../task-routing.md)). The existing 335 tests are the safety net and do not change. [Decision record](../../architecture-decisions.md) overrides older text.

## 3. Context and scope

The change touches only the Rust workspace and its tooling. Portal, migrations, deployment and the HTTP contract are unchanged.

## 4. Solution strategy

| Decision | Choice | Reason |
|---|---|---|
| Layout | Ports and adapters in separate crates | The compiler enforces the direction of dependencies; an `olympus-domain` that lacks `sqlx` in its manifest cannot use it |
| Decisions versus SQL | Functional core, imperative shell | Pure functions decide (retry, settle, validate); adapters load, call them and write inside one transaction |
| Ports | One use-case-sized method, one transaction when it writes | No generic unit of work leaks `PgPool` or a transaction into `olympus-app` |
| Migration | Strangler facade in `olympus-core` | Old imports and tests keep compiling until the last card |
| Enforcement | `cargo xtask arch`: `cargo metadata` for crate edges, a `syn` scan for code rules, clippy bans for calls | Three cheap mechanisms, each catching what the others cannot |
| Debt | Shrink-only baseline checked against `origin/main` | The rules apply to new code on day one while old code is fixed card by card |
| SQL | `.sql` files with `include_str!` | Readable and formattable SQL, and a checkable rule instead of one-line strings in handlers |

## 5. Building blocks

```mermaid
flowchart TD
  api[olympus-api: HTTP only] --> app
  orch[olympus-orchestrator: loop] --> app
  api --> platform
  orch --> platform
  app[olympus-app: use cases and ports] --> domain
  pg[olympus-postgres: adapters and SQL files] --> app
  pg --> domain
  blob[olympus-blobstore] --> app
  platform[olympus-platform: telemetry, settings, clock] --> domain
  testkit[olympus-testkit: test only] --> pg
  testkit --> blob
  main[main.rs and wiring.rs] -.build adapters.-> pg
  main -.-> blob
  domain[olympus-domain: pure rules]
```

Allowed edges and the placement table are in [Rust architecture rules](../../rust-architecture.md); the machine-readable form is `tools/arch/rules.toml`.

## 6. Runtime view

`POST /runs` today: handler → `start_run(pool, …)` in core → SQL. After: handler parses the request → `StartRun` use case in `olympus-app` → `RunStarter` port → Postgres adapter runs one transaction using the domain's validation and graph functions. The orchestrator's `Dispatcher` calls `ClaimQueue` and `ResultCommitter` ports the same way. Fenced-lease and atomic-settlement behavior stays inside the adapters and is tested by the existing PostgreSQL suites.

## 7. Deployment view

Unchanged: the same two binaries and images.

## 8. Cross-cutting concepts

- **Errors:** `thiserror` enums per crate; adapters map `sqlx::Error` to port errors; `ApiError` maps to HTTP.
- **Time and configuration:** injected through `Clock` and `from_lookup` functions; only `olympus-platform` and `main.rs` touch the process.
- **Tests:** domain decisions as unit tables; use cases against in-memory fakes; adapters and HTTP against the disposable PostgreSQL through `olympus-testkit`.

## 9. Decisions

[ARCH-39](../../architecture-decisions.md) records the layout and the enforcement. Alternatives considered and rejected:

| Alternative | Why not |
|---|---|
| B. Folders inside two crates (domain, application, infrastructure) enforced by a test | Weaker: `pub(crate)` lets code cross the boundary and a test is easier to bypass than a missing dependency |
| C. Minimal cleanup without new crates | Leaves `RunStatus` and `sqlx` in one crate, which is the cause of the large files |
| A generic `UnitOfWork` or transaction trait | Leaks storage types into `olympus-app` and is heavy in Rust; coarse ports keep atomicity inside one adapter method |

## 10. Quality requirements

The check finishes in seconds and offline. A new violation is reported with file, line and the fix. Behavior preservation is measured by the unchanged test suite after every card.

## 11. Risks and technical debt

| Risk | Mitigation |
|---|---|
| Transaction-heavy code (claims, result commit) makes thin use cases that only forward to a port | Accept it: the value is pure decisions and enforced boundaries, not ceremony. Keep use cases only where they coordinate more than one port, such as artifact upload |
| A move changes behavior silently | Unchanged test assertions, reviewer comparison of status codes and bodies, `high` review effort on concurrency and identity cards |
| Agents weaken the guardrails | Protected paths, owner merges, baseline ratchet against `origin/main`, permits that need a reason comment |
| The `syn` scan misses aliased paths | Documented limit; clippy `disallowed-methods` covers resolved calls |
| 21 serial cards take long | Guardrails first, so every later card is checked, and the facade keeps the workspace green at each step |

## 12. Glossary

Port: a trait in `olympus-app` that a use case needs. Adapter: an implementation of a port in an infrastructure crate. Composition root: the code that builds adapters (`main.rs`, `wiring.rs`). Baseline: the recorded list of existing violations that may only shrink. Facade: re-exports in `olympus-core` that keep old paths compiling.
