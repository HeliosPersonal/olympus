# Epic — staging-evidence

**Spec** [spec.md](../spec.md) · **Design** [sad.md](../sad.md) · **Data model** [data-model.md](../data-model.md) · **API** [Version 1 interface](../contracts/interface.md) · **ADR** [0001](../adr/0001.md)

## Goal

Trace an approved staging workflow dispatch to exact commit and image digests, Kubernetes observed runtime and synthetic smoke evidence.

## Scope

- **In** Observe staging for a configured interval, preserve interrupted samples and stop production handoff on a failed or unverified candidate.
- **Out** Production promotion writes, arbitrary environment provisioning and real production data are handled separately.

## Task map

```mermaid
flowchart LR
    T1["T1 Store a pinned staging delivery and immutable verdict"]
    T2["T2 Validate the delivery correlation contract"]
    T3["T3 Reconcile GitHub delivery by operation key"]
    T4["T4 Qualify rollout against the candidate digest"]
    T5["T5 Capture synthetic learner smoke evidence"]
    T6["T6 Collect a bounded staging observation window"]
    T7["T7 Compute a fail-closed verdict and return findings"]
    T8["T8 Expose the staging evidence projection"]
    T9["T9 Render delivery evidence and findings in the task inspector"]
    T10["T10 Verify end-to-end staging with mock and explicit live gates"]
    T1 --> T3
    T2 --> T3
    T3 --> T4
    T2 --> T5
    T4 --> T5
    T1 --> T6
    T2 --> T6
    T4 --> T7
    T5 --> T7
    T6 --> T7
    T7 --> T8
    T8 --> T9
    T8 --> T10
    T9 --> T10
```

## Tasks

See [tracker](tracker.md) and [tasks.json](../tasks.json).

| # | Task | Layer | Blocked by | DoD |
| --- | --- | --- | --- | --- |
| T1 | [Store a pinned staging delivery and immutable verdict](t1-store-a-pinned-staging-delivery-and-immutable-verdict.md) | migration | — | Pass the planned test for AC-01 in tests/staging-store.test.js and record verification output. |
| T2 | [Validate the delivery correlation contract](t2-validate-the-delivery-correlation-contract.md) | ports | — | Pass the planned test for AC-02 in tests/staging-contract.test.js and record verification output. |
| T3 | [Reconcile GitHub delivery by operation key](t3-reconcile-github-delivery-by-operation-key.md) | infra | T1, T2 | Pass the planned test for AC-03 in tests/staging-delivery.test.js and record verification output. |
| T4 | [Qualify rollout against the candidate digest](t4-qualify-rollout-against-the-candidate-digest.md) | app | T3 | Pass the planned test for AC-04 in tests/staging-rollout.test.js and record verification output. |
| T5 | [Capture synthetic learner smoke evidence](t5-capture-synthetic-learner-smoke-evidence.md) | app | T2, T4 | Pass the planned test for AC-05 in tests/staging-smoke.test.js and record verification output. |
| T6 | [Collect a bounded staging observation window](t6-collect-a-bounded-staging-observation-window.md) | infra | T1, T2 | Pass the planned test for AC-06 in tests/staging-observe.test.js and record verification output. |
| T7 | [Compute a fail-closed verdict and return findings](t7-compute-a-fail-closed-verdict-and-return-findings.md) | domain | T4, T5, T6 | Pass the planned test for AC-07 in tests/staging-verdict.test.js and record verification output. |
| T8 | [Expose the staging evidence projection](t8-expose-the-staging-evidence-projection.md) | ports | T7 | Pass the planned test for AC-08 in tests/staging-api.test.js and record verification output. |
| T9 | [Render delivery evidence and findings in the task inspector](t9-render-delivery-evidence-and-findings-in-the-task-inspector.md) | ui | T8 | Pass the planned test for AC-09 in tests/staging-evidence.spec.js and record verification output. |
| T10 | [Verify end-to-end staging with mock and explicit live gates](t10-verify-end-to-end-staging-with-mock-and-explicit-live-gates.md) | tests | T8, T9 | Pass the planned test for AC-10 in tests/fixtures/staging/ and record verification output. |

## Risks / Hard rules

Grant staging only to the least-privileged delivery and observer accounts. Store redacted evidence and references to controlled CI and OpenTelemetry sources, excluding bot tokens, database credentials and real learner identifiers. An agent never writes to the cluster directly.
