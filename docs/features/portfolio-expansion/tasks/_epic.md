# Epic — Portfolio features after the production-only proof

Extend the verified core to existing and new projects, configurable workflow and release routes, and ongoing operations without changing the owner approval boundary.

Cross-package prerequisite: **constant-learning-poc/T16**. Follow the [serial implementation order](../../../implementation-plan.md#one-task-at-a-time).

[Spec](../spec.md) · [Architecture](../sad.md) · [Verification](../test-plan.md) · [Progress](tracker.md)

```mermaid
flowchart LR
  T1
  T1 --> T15
  T6 --> T15
  T7 --> T15
  T1 --> T2
  T2 --> T16
  T16 --> T17
  T17 --> T18
  T17 --> T19
  T18 --> T20
  T19 --> T20
  T19 --> T21
  T20 --> T21
  T20 --> T22
  T21 --> T22
  T3
  T3 --> T4
  T4 --> T5
  T6 --> T5
  T5 --> T15
  T7 --> T6
  T1 --> T7
  T2 --> T8
  T9
  T11
  T12
  T13
  T1 --> T14
  T1 --> T10
  T15 --> T10
  T2 --> T10
  T3 --> T10
  T4 --> T10
  T5 --> T10
  T6 --> T10
  T7 --> T10
  T8 --> T10
  T9 --> T10
  T11 --> T10
  T12 --> T10
  T13 --> T10
  T14 --> T10
```
