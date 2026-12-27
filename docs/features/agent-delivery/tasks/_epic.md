# Epic — Independent agent execution and candidate verification

Run role-separated developer and QA work behind a common scoped task contract, then connect exact, independently verified evidence to the release pipeline.

Cross-package prerequisite: **rust-core/T15**. Follow the [serial implementation order](../../../implementation-plan.md#one-task-at-a-time).

[Spec](../spec.md) · [Architecture](../sad.md) · [Verification](../test-plan.md) · [Progress](tracker.md)

```mermaid
flowchart LR
  T1
  T1 --> T2
  T2 --> T3
  T3 --> T4
  T4 --> T5
  T5 --> T6
  T6 --> T7
  T7 --> T8
  T8 --> T9
  T9 --> T10
  T10 --> T11
  constant-learning-poc_T5["constant-learning-poc/T5"] --> T11
  T11 --> T12
  T12 --> T13
  T13 --> T14
  T14 --> T15
  T15 --> T16
  T16 --> T17
  T17 --> T18
```
