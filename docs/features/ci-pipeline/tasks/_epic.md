# Epic — CI pipeline structure and conventions

Restructure the CI pipeline into focused, clearly named workflows, make its conventions executable, harden its security, make its output informative and document it. The package starts after rust-architecture T6 (it needs the architecture check and its baseline engine) and rust-architecture T7 waits for its last card.

[Spec](../spec.md) · [Architecture](../sad.md) · [Verification](../test-plan.md) · [Progress](tracker.md)

```mermaid
flowchart LR
  T1 --> T2
  T2 --> T3
  T3 --> T4
  T4 --> T5
  T5 --> T6
```
