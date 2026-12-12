---
status: Draft
owner: "Olympus delivery lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Test plan — helios-delivery

## Levels

Run local unit checks for pure rules, contract/integration fixtures for CI and the portal, and a live smoke check only after authorization.

## AC coverage

| Acceptance criterion | Level | Test behavior |
|---|---|---|
| AC-01 | Unit or contract integration / CI fixture | Review fixture with missing Azure identity and absent Infisical staging environment. |
| AC-02 | Unit or contract integration / CI fixture | Valid staging record, immutable digest, target revision, invalid references, production-binding rejection. |
| AC-03 | Unit or contract integration / CI fixture | Fixture detects replacement and verifies a plan with a dedicated staging namespace. Explicitly record skipped Azure plan if authentication is unavailable. |
| AC-04 | Unit or contract integration / CI fixture | Use a staging-only dispatch fixture with a pinned non-main SHA. Reject failed checks, changed/unknown refs, main and a production context. Assert the job graph and adapter emit no production job or dispatch. A replay reconciles the producing workflow run without rebuilding. |
| AC-05 | Unit or contract integration / CI fixture | Test mismatch, duplicate request and proof that build, desired record and manifest use an identical digest. |
| AC-06 | Unit or contract integration / CI fixture | Rollout success, timeout, digest mismatch, partial artifacts and redaction fixtures. |
| AC-07 | Unit or contract integration / CI fixture | Healthy endpoint, failed readiness, timeout and unavailable staging fixture report distinct outcomes. |
| AC-08 | Live integration with explicit approval | Live integration is skipped with explicit blocker until the owner authorizes staging changes and the prerequisites exist. |

## Edge cases / error paths

Exercise absent credentials, a mismatched project or target, unknown evidence, replay, timeout and a protected production action with no approval. Failures report the specific gate and make no unintended writes.

## Test data

Use fake SHA and digest strings, mocked CI evidence and isolated bot/data fixtures. Test environment names must make cross-environment substitution observable. Raw secrets and Terraform state never enter fixtures or reports.

## NFR validation (load)

Replay concurrent equivalent requests and verify only one authorized action. Exercise one unrelated target at the same time and confirm disjoint targets do not share results. Record latency from request to evidence with a fixture run and establish the real baseline during the pilot.

## CI placement

Run unit and dry integration tests in the relevant repository checks before review. Live smoke is a separately approved gated job. Flag every skipped integration explicitly, including absent cluster, bot, identity or runner access.
