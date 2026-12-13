---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Test plan — staging-evidence

## Levels

Use unit tests for reducers and contracts, SQLite or API integration for persistence and scope, and Playwright for the owner and observer flow. Use deterministic synthetic CLI and CI fixtures.

## AC coverage

| Acceptance | Task | Proposed test | Proof |
| --- | --- | --- | --- |
| AC-01 | 01 | tests/staging-store.test.js | Intent, evidence and event uniqueness |
| AC-02 | 02 | tests/staging-contract.test.js | Authenticated intake and redacted projection with mock source. Reject missing producer provenance and verified rollout without digest or generation. Retain authenticated timeouts as non-ready partial evidence. |
| AC-03 | 03 | tests/staging-delivery.test.js | Authorized Actions dispatch seam and authenticated outcome lookup |
| AC-04 | 04 | tests/staging-rollout.test.js | Observed artifact comparison plus explicit incomplete state |
| AC-05 | 05 | tests/staging-smoke.test.js | Resolve pinned per-project profile. Constant Learning starts a lesson, answers a card and checks persisted progress; an approved starter runs its own isolated fixture. Reject profile/generation mismatch. |
| AC-06 | 06 | tests/staging-observe.test.js | Restart-safe timestamped telemetry and per-candidate deduplication. Replace the workload mid-window using the same digest but a different generation, then with a different digest; neither may verify the old window. |
| AC-07 | 07 | tests/staging-verdict.test.js | Exact digest/generation, pinned profile, complete observations and supersession. An authoritative generation change immediately before the final verdict denies ready. |
| AC-08 | 08 | tests/staging-api.test.js | Existing project authorization and immutable handoff payload |
| AC-09 | 09 | tests/staging-evidence.spec.js | Reuse run card, audit entries, status tags and evidence links |
| AC-10 | 10 | package.json | End-to-end mock outcomes and a scoped real-host checklist |

## Edge cases / error paths

Exercise every AC with its named fixture. Include duplicate keys, denied roles, stale binding revisions, malformed output, lost responses and process restarts. A live external test is opt-in and must report missing bindings.

## Test data

Use test database directories, a fake clock and synthetic project identifiers and digests. Grant the live smoke runner only scoped staging access and test identities.

## NFR validation (load)

A missing or stale report cannot become a pass. Evidence must retain source timestamps, immutable identifiers and correlation keys. Start pilot load with bounded concurrent runs under crash injection. Capture timing, compare repeated outcomes and report any unvalidated production capacity.

## CI placement

Run npm build and the relevant unit, API and browser tests after code changes. Run real client and staging tests in explicit jobs only after preflight. Report skips and reason.

## Cross-feature autonomy acceptance

Use the durable executor, isolated delivery route and synthetic learner fixture. Start one authorized backlog task, close the browser, and require the server to finish execution, reviewer evidence, CI, staging rollout, E2E and the complete observation window without any intermediate human event. Verify one run/candidate lineage and all artifact references at Ready for production. Force an in-budget retryable finding and prove a new attempt resumes from the checkpoint. Force missing evidence and prove the same run blocks without readiness. Reopen the UI only to verify the result. The staging task may present its output to a simulated approval consumer to exercise the handoff contract. Real approval, dispatch, observation and regression behavior belong to [promotion rehearsal T7](../production-promotion/tasks/t7.md) and [authorized handover T8](../production-promotion/tasks/t8.md).
