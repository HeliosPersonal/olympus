# Epic — helios-delivery

> [Spec](../spec.md) · [Design](../sad.md) · [ADR](../adr/0001-delivery-boundary.md) · [Tests](../test-plan.md)

## Goal

Prove access independently and deploy one candidate built by the isolated Constant Learning staging producer to an isolated staging namespace from Helios desired state, with rollout and HTTP readiness evidence.

## Scope

- **In:** GitHub Actions applies Helios desired state. Constant Learning builds and tests the source and publishes the digest. The current production deployment remains intact during the staging pilot.
- **Out:** Production migration, centralized secret-value access and GitOps-controller adoption are outside this slice. The staging-evidence feature owns the synthetic learner business journey. Olympus backlog execution consumes the resulting evidence in a later slice.

## Task map

```mermaid
flowchart LR
  T1["T1 — Collect a redacted staging readiness report"]
  T2["T2 — Validate the Helios target record"]
  T3["T3 — Plan the dedicated staging namespace"]
  T4["T4 — Publish immutable CI candidate outputs"]
  T5["T5 — Apply the digest-pinned staging candidate"]
  T6["T6 — Record requested and observed rollout evidence"]
  T7["T7 — Check staged Constant Learning HTTP readiness"]
  T8["T8 — Prove the isolated live staging cutover"]
  T1 --> T2
  T2 --> T3
  T3 --> T5
  T4 --> T5
  T5 --> T6
  T6 --> T7
  T1 --> T8
  T7 --> T8
```

## Tasks

See [tracker](tracker.md) and [machine contract](../tasks.json). Cross-repository work must use the named checkout, and live authorization gates stay separate from the task dependency graph.

| # | Task | Layer | Blocked by | DoD |
|---|---|---|---|---|
| T1 | Collect a redacted staging readiness report | docs | — | the report separates verified repository, runner and cluster, Infisical and personal Azure access, marks unavailable evidence, and requests no secret values or live changes |
| T2 | Validate the Helios target record | infra | T1 | the target identifies an immutable candidate and separate staging bindings, and production bindings or mutable tags are rejected |
| T3 | Plan the dedicated staging namespace | infra | T2 | the namespace is separate and any unexpected shared resource replacement is blocked before apply |
| T4 | Publish immutable CI candidate outputs | wiring | — | Pin the approved non-main SHA, verify producer run and digest, and prove no production job or write authority exists. |
| T5 | Apply the digest-pinned staging candidate | wiring | T3, T4 | it verifies the source SHA and digest against the producing workflow, renders matching manifests and serializes rollout for that project and target |
| T6 | Record requested and observed rollout evidence | tests | T5 | CI records the requested and observed digest, rollout result and run reference, and never reports a failed or mismatched attempt as verified |
| T7 | Check staged Constant Learning HTTP readiness | tests | T6 | the readiness result and evidence refer to the same staging digest, and only a healthy endpoint satisfies the deployment readiness gate |
| T8 | Prove the isolated live staging cutover | infra | T1, T7 | the exact digest becomes available on the isolated endpoint and HTTP readiness passes without using production resources |

## Risks / Hard rules

An overlay does not prove a live workload or secret environment. The known Infisical project returned no matching staging environment. Personal Azure backend access is unverified. Keep live writes disabled until configured identities, namespace, secret binding, data, bot and smoke endpoint are verified.
