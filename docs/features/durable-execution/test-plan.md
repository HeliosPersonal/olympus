---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Test plan — durable-execution

## Levels

Use unit tests for reducers and contracts, SQLite or API integration for persistence and scope, and Playwright for the owner and observer flow. Use deterministic synthetic CLI and CI fixtures.

## AC coverage

| Acceptance | Task | Proposed test | Proof |
| --- | --- | --- | --- |
| AC-01 | 01, 08 | tests/execution-store.test.js; tests/execution-api.test.js | T1 proves immutable storage and uniqueness. T8 proves fresh branch resolution, original run replay, and authenticated Start behavior. |
| AC-02 | 02 | tests/execution-leases.test.js | Lease token, interval, fake clock and transaction recovery |
| AC-03 | 03 | tests/execution-contract.test.js | TaskInput and TaskResult validation with bounded output |
| AC-04 | 04 | tests/codex-adapter.test.js | Local executable discovery, argv, cancellation, portable fixture and ambient-access sentinel |
| AC-05 | 05 | tests/claude-adapter.test.js | Local executable discovery, argv, cancellation, portable fixture and ambient-access sentinel |
| AC-06 | 06 | tests/execution-recovery.test.js | Runner lifecycle, action operation keys and delivery separation |
| AC-07 | 07 | tests/execution-policy.test.js | Bounded step attempts, terminal states and owner decision records |
| AC-08 | 08 | tests/execution-api.test.js | API role, project ownership, stale revision, read-only observer |
| AC-09 | 09 | tests/durable-run.spec.js | Existing task inspector and audit views with cursor polling |
| AC-10 | 10 | package.json | Client parity, model routing evidence and approval-before-live fixture |

## Edge cases / error paths

Exercise every AC with its named fixture. Include duplicate keys, denied roles, stale binding revisions, malformed output, lost responses and process restarts. A live external test is opt-in and must report missing bindings.

For versioned task workspace callers, verify the [canonical Start contract](contracts/openapi.yaml) against concurrent edits. Reject a stale expected task revision before the first run, return the original snapshot on identical replay, and reject a changed expected revision with the same key. Verify original pilot callers without the additive field still follow their original fence. Reject a missing, invalid or cross-origin anti-CSRF value on cookie-authenticated mutations.

## Test data

Use test database directories, a fake clock and synthetic project identifiers and digests. Grant the live smoke runner only scoped staging access and test identities.

## NFR validation (load)

Run and checkpoint writes are atomic across a process crash. Queue selection and lease updates require an indexed lookup. Start pilot load with bounded concurrent runs under crash injection. Capture timing, compare repeated outcomes and report any unvalidated production capacity.

## CI placement

Run npm build and the relevant unit, API and browser tests after code changes. Run real client and staging tests in explicit jobs only after preflight. Report skips and reason.
