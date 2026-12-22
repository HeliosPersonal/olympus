# Epic — Rust control plane, PostgreSQL and portal foundations

Establish the Rust workspace, independent API and orchestrator processes, PostgreSQL state and queue, authorized portal and recoverable artifact storage with a measured synthetic concurrency target.

Cross-package prerequisite: **platform-foundation/T6**, the last Phase 0 fixture card. Platform-foundation T7–T9 continue under their own live authorization. Follow the [serial implementation order](../../../implementation-plan.md#one-task-at-a-time).

[Spec](../spec.md) · [Architecture](../sad.md) · [Verification](../test-plan.md) · [Progress](tracker.md)

```mermaid
flowchart LR
  T1
  T1 --> T16
  T1 --> T2
  T16 --> T2
  T2 --> T3
  T3 --> T4
  T4 --> T5
  T5 --> T6
  T6 --> T7
  T7 --> T8
  T8 --> T9
  T9 --> T10
  T10 --> T11
  T11 --> T12
  T12 --> T13
  owner-channel_T7["owner-channel/T7"] --> T13
  T13 --> T14
  T12 --> T15
```
