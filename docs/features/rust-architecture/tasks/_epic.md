# Epic — Rust architecture and AI-drift guardrails

Give the Rust workspace one enforced layered structure (ports and adapters) and make every rule executable, so that agents that write code after this package cannot drift from it. The package is behavior-preserving. Guardrails come first (T1 to T6); the CI package then restructures the pipeline; the refactor proceeds slice by slice behind a shrinking baseline (T7 to T18); T21 deletes `olympus-core` and closes the documents. The remaining cards were simplified under ARCH-41. rust-core waits for T21.

[Spec](../spec.md) · [Architecture](../sad.md) · [Verification](../test-plan.md) · [Progress](tracker.md)

```mermaid
flowchart LR
  T1 --> T2
  T2 --> T3
  T3 --> T4
  T4 --> T5
  T5 --> T6
  T6 --> T7
  T7 --> T8
  T8 --> T22
  T22 --> T23
  T23 --> T24
  T24 --> T9
  T9 --> T10
  T10 --> T11
  T11 --> T12
  T12 --> T17
  T17 --> T15
  T15 --> T16
  T16 --> T18
  T18 --> T21
```
