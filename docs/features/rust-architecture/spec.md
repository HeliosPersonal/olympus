---
status: Draft
authority: ARCH-39, ARCH-41
---

# Specification — Rust architecture and AI-drift guardrails

## 1. Context

The Rust workspace works and passes formatting, clippy and 335 tests, but its layering is not enforced. `olympus-core` mixes pure rules with SQL, about 170 `sqlx` queries sit in `olympus-core` and 36 in the HTTP handlers of `olympus-api`, and the rule "domain modules must not import `sqlx`" is written down but not checked. Agents write most of the code, so every undocumented or unchecked rule drifts. This package restructures the workspace into a ports-and-adapters layout and makes the rules executable. [Findings and rules](../../rust-architecture.md) · [Architecture](sad.md) · [Decisions ARCH-39 and ARCH-41](../../architecture-decisions.md)

## 2. Scope

Behavior-preserving restructuring plus executable guardrails. No new feature, no HTTP, SQL, log or metric change. The package runs before the remaining rust-core cards (T11 to T15), which wait for its last card.

## 3. Boundaries

No live access, credentials or production action. Protected files (CI workflows, `AGENTS.md`, `CLAUDE.md`, `tools/arch/rules.toml`, `clippy.toml`, the lint tables, `crates/olympus-xtask/`, `.claude/settings.json`; `tools/arch/baseline.toml` may be edited by any card but only to shrink it, except that a rule new in the same change may record its existing violations once) are changed only by the cards that name them, and the owner merges those pull requests. A test assertion never changes to make a move pass.

## 4. User stories

### US-01

As the Olympus owner, I want the Rust code to follow one enforced layered structure so that every agent that writes code after me stays inside the same rules.

## 5. Acceptance criteria

### AC-01 — One command runs every rule

`cargo xtask check` runs fmt, clippy, the architecture rules and the tests, reports every failing step and exits non-zero on any failure. `cargo xtask arch` runs only the architecture rules and exits within 5 seconds on the real workspace. Every violation prints as `<rule> <path>:<line> <message>` with a link to the rules document.

### AC-02 — The crate dependency matrix is enforced

Each workspace crate has an allow-list of workspace and external dependencies in `tools/arch/rules.toml`. A dependency outside it, or a crate without an entry, fails the check. Existing violations are recorded in `tools/arch/baseline.toml`; an entry that no longer matches fails as stale; CI fails when the baseline grows against `origin/main`. The check runs offline and finishes within 5 seconds on the real workspace.

### AC-03 — Source rules are enforced from the syntax tree

The check finds `sqlx` outside `olympus-postgres` and `olympus-testkit`, `axum` outside `olympus-api`, wall-clock reads, environment reads, weak error types, unpermitted lint escapes, files over 400 code lines, impure domain code, hand-built HTTP error bodies, detached tasks, adapter crates named outside the composition roots and test hooks exported from production crates. Each rule is proven by a fixture that fails and one that passes.

### AC-04 — Clippy backs the rules

`clippy.toml` disallows `Utc::now`, `SystemTime::now`, `env::var`, `env::var_os`, `process::exit` and `tokio::spawn`, and the workspace lints deny holding a lock or a `RefCell` borrow across an await. Sanctioned boundaries carry a reasoned allow that the architecture check permits.

### AC-05 — Agents use the same check CI runs

`AGENTS.md` tells agents to run `cargo xtask check`, follow the placement table and leave the protected paths alone. The SDD resolver lists the architecture check, and a Claude Code hook reports violations after each Rust edit without blocking. CI runs the same check in the `ci-pipeline` package.

### AC-06 — The domain is pure

`olympus-domain` contains ids, statuses, transition tables, the workflow graph, validation and retry decisions with no `sqlx`, `tokio`, `axum`, file, network or environment use, and its decisions are tested without a database. The module cycle between receipts, transitions and retry is gone.

### AC-07 — A reference slice shows the layout

Artifact upload and read run through use cases and ports in `olympus-app`, an adapter in `olympus-postgres`, a byte store in `olympus-blobstore` and thin handlers in `olympus-api`, with the existing artifact tests passing unchanged.

### AC-08 — Storage infrastructure and test harness have their own crates

Pool, migrations, roles, audit and history live in `olympus-postgres`; the disposable database, manual clock, fixtures and Azurite store live in `olympus-testkit`. Database tests still fail without `OLYMPUS_TEST_DATABASE_URL`.

### AC-09 — Workflow use cases sit behind ports

All workflow and claim SQL lives in `olympus-postgres`. The orchestrator reaches it through the ports `WorkQueue`, `StepEngine` and `Housekeeping`, each writing method one use-case-sized transaction; only its composition root names adapters. Concurrency, restart, rollback and fencing tests pass with unchanged assertions.

### AC-10 — The API only maps HTTP

`olympus-api` has no SQL and no production `sqlx` dependency. Its routes call the ports `IdentityStore`, `MemberAdmin`, `PortalReads`, `RunCommands` and `WebhookLedger`. One `ApiError` type produces every error body, and bodies and status codes are identical to today.

### AC-11 — Errors are typed and roots are thin

No production signature returns `String`, `()` or a boxed error as its error. Telemetry, shutdown, settings and `SystemClock` live in `olympus-platform`. `main.rs` and `wiring.rs` are the only places that build adapters.

### AC-12 — Production code has no test hooks

No port, use case or binary carries a test hook. Failpoints for storage steps and fixture-only role setup live in `olympus-postgres` behind its `testing` feature, which only dev-dependencies and `olympus-testkit` enable.

### AC-13 — The migration is finished and documented

`olympus-core` is deleted, `tools/arch/baseline.toml` has no entry for a product crate (size limits of `olympus-xtask` may stay), and the conventions, agent instructions and architecture map describe the finished layout.

## 6. Non-functional requirements

- The architecture check runs offline and needs no database.
- Test totals after each card are not lower than before it, with zero ignored or skipped tests.
- Each card is one pull request.

## 7. Refactoring rules

The open cards T10 to T21 follow these rules. The cards link here instead of repeating them.

- **Behavior is preserved.** HTTP status codes and bodies, SQL semantics, log fields, metric names and span names do not change. No test assertion changes; T21 deletes the three facade test files. Imports, constructor calls and type names that a move forces change in the RED commit and are listed in the pull request.
- **RED is a tightened baseline.** The test author deletes the baseline entries the card names and updates the forced call sites, so `cargo xtask arch` or the build fails. A card adds new tests only where its Test cases say so. The implementer does not edit the test author's files.
- **Move first, then wire.** T10 and T11 move files unchanged (`git mv`), so the reviewer can check them with `git diff -M`. T12, T15 and T16 add ports.
- **Facade.** `olympus-core` re-exports moved items at their old paths until T21, without logic, so untouched tests keep compiling.
- **The baseline never grows.** Moving debt to another file of `olympus-core` counts as growth. Move code to its target crate instead.
- **Protected files.** Only T21 changes `tools/arch/rules.toml` or `crates/olympus-xtask/`. T10 to T18 need no rule change. If one appears necessary, stop and ask the owner.

## 8. Open questions

None. Recorded as explicit non-goals: unifying the two API error shapes; splitting the large files of `olympus-xtask`; the production orchestrator loop does not dispatch steps today (found during exploration, recorded in T12); `/readyz` is listed in `route_class` but not registered; the rate-limit buckets and the JWKS cache are per process.
