# Epic — production-promotion

> [Spec](../spec.md) · [Design](../sad.md) · [ADR](../adr/0001-delivery-boundary.md) · [Tests](../test-plan.md)

## Goal

Require human approval for the exact staged candidate and current destination. Enforce the gate on every supported production entry point. Correlate CI and post-release observation with the same task, digest and target, and emit a linked finding when necessary.

## Scope

- **In:** The live pilot is Constant Learning. Helios owns desired deployment state, GitHub Actions applies it and production requires manual approval. Preserve existing production until the owner authorizes a reviewed transition. Dispatch fields are requests, never authorization proof.
- **Out:** Automatic approval, autonomous rollback, migration of other applications and read access to secret values are outside this slice. Constant Learning pilot production requires a staging dependency before its manual gate. The environment selector still supports staging-only and production-only. A production-only workflow can validate configuration and rehearse; actual production writes remain disabled until a separately implemented equivalent pre-release verification policy succeeds, with manual approval still required.

## Task map

```mermaid
flowchart LR
  T1["T1 — Model a single-use approval for the exact candidate"]
  T2["T2 — Persist decisions and reserve a dispatch exactly once"]
  T3["T3 — Expose the manual approval and denial in Olympus"]
  T4["T4 — Gate the Helios production write job"]
  T5["T5 — Close the Constant Learning legacy deployment path"]
  T6["T6 — Observe production and attach an actionable finding"]
  T7["T7 — Rehearse the controlled production promotion"]
  T8["T8 — Verify the live production handover after approval"]
  T1 --> T2
  T2 --> T3
  T2 --> T4
  T4 --> T5
  T2 --> T6
  T4 --> T6
  T3 --> T7
  T4 --> T7
  T5 --> T7
  T6 --> T7
  T7 --> T8
```

## Tasks

See [tracker](tracker.md) and [machine contract](../tasks.json). Cross-repository work must use the named checkout, and live authorization gates stay separate from the task dependency graph.

| # | Task | Layer | Blocked by | DoD |
|---|---|---|---|---|
| T1 | Model a single-use approval for the exact candidate | domain | — | Verify exact-candidate manual approval, transitive staging prerequisite, staging-only operation and denial of unsupported production-only release. |
| T2 | Persist decisions and reserve a dispatch exactly once | migration | T1 | audit decisions are append-only and at most one dispatch operation is recorded for the promotion |
| T3 | Expose the manual approval and denial in Olympus | ui | T2 | the UI shows the exact digest, both target contexts and the associated evidence, writes an attributable decision, and blocks read-only sessions or outdated candidates |
| T4 | Gate the Helios production write job | infra | T2 | CI atomically claims authorization from the trusted Olympus authority for the exact artifact and desired revision, and denies missing or mismatched approval, untrusted identity, or a claim by another operation before any protected write |
| T5 | Close the Constant Learning legacy deployment path | infra | T4 | changing application source alone cannot authorize production and only the protected Helios path can write after cutover |
| T6 | Observe production and attach an actionable finding | wiring | T2, T4 | Olympus reports deployed, failed, or inconclusive with verifiable evidence and links an attributable finding to the task when intervention is needed |
| T7 | Rehearse the controlled production promotion | tests | T3, T4, T5, T6 | denial reaches no protected write, the success path preserves the exact digest, and the rehearsal yields auditable outcome evidence |
| T8 | Verify the live production handover after approval | tests | T7 | the exact approved digest is observed, all legacy routes fail closed, and the production observation result is recorded |

## Risks / Hard rules

The current app workflow can deploy on a push to main. An Olympus UI approval alone would leave that path open. Enforce approval before the production write at the trusted deployment boundary and retire or gate every legacy write path before any live cutover.
