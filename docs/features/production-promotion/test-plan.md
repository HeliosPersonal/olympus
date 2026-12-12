---
status: Draft
owner: "Olympus release lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Test plan — production-promotion

## Levels

Run local unit checks for pure rules, contract/integration fixtures for CI and the portal, and a live smoke check only after authorization.

## AC coverage

| Acceptance criterion | Level | Test behavior |
|---|---|---|
| AC-01 | Unit or contract integration / CI fixture | Prove staging-only is valid, pilot production-before-staging is denied, production-only without equivalent implemented proof is denied, and stale version/different digest/conflicting decision cannot authorize production. Matched proof still requires the manual decision. |
| AC-02 | Unit or contract integration / CI fixture | Verify back-to-back and concurrent approvals, conflict on changed desired revision, additive migration and restart replay. Include claim denial for another workflow identity or operation and successful replay by the same identity and operation. |
| AC-03 | Unit or contract integration / CI fixture | Verify authorization denial, clear evidence display, stale conflict, idempotent repeat and attributable audit. |
| AC-04 | Unit or contract integration / CI fixture | Simulate direct dispatch, forged/stale authorization, an untrusted workflow identity, duplicate operation replay, concurrent different operation claim and mismatched digest. |
| AC-05 | Unit or contract integration / CI fixture | Simulate pushes and reruns. Check workflow token and runner privilege inventory for parallel write paths. |
| AC-06 | Unit or contract integration / CI fixture | Use success, failure, stale and absent health fixtures; prove deduplication and exact evidence linkage. |
| AC-07 | Unit or contract integration / CI fixture | CI verifies complete dry rehearsal and negative bypass cases. |
| AC-08 | Live integration with explicit approval | Live integration is skipped with the concrete reason until owner sign-off, runner permission and rollout readiness exist. |

## Edge cases / error paths

Exercise absent credentials, a mismatched project or target, unknown evidence, replay, timeout and a protected production action with no approval. Failures report the specific gate and make no unintended writes.

## Test data

Use fake SHA and digest strings, mocked CI evidence and isolated bot/data fixtures. Test environment names must make cross-environment substitution observable. Raw secrets and Terraform state never enter fixtures or reports.

## NFR validation (load)

Replay concurrent equivalent requests and verify only one authorized action. Exercise one unrelated target at the same time and confirm disjoint targets do not share results. Record latency from request to evidence with a fixture run and establish the real baseline during the pilot.

## CI placement

Run unit and dry integration tests in the relevant repository checks before review. Live smoke is a separately approved gated job. Flag every skipped integration explicitly, including absent cluster, bot, identity or runner access.
