# Epic — Constant Learning production-only proof

Prove the first Olympus release end to end using the existing React UI, new Rust core and a disposable exact-image check. Constant Learning has one live target, production, with separate owner approval for promotion and rollback.

Cross-package prerequisites: **owner-channel/T7** and **platform-foundation/T9**. Follow the [serial implementation order](../../../implementation-plan.md#one-task-at-a-time).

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
  agent-delivery_T12["agent-delivery/T12"] --> T10
  T10 --> T11
  agent-delivery_T14["agent-delivery/T14"] --> T11
  rust-core_T14["rust-core/T14"] --> T11
  T11 --> T20
  T20 --> T21
  T21 --> T12
  T18 --> T22
  T22 --> T12
  T11 --> T12
  T18 --> T12
  T11 --> T19
  T19 --> T14
  T12 --> T13
  T13 --> T14
  T14 --> T17
  agent-delivery_T14["agent-delivery/T14"] --> T17
  agent-delivery_T18["agent-delivery/T18"] --> T17
  T14 --> T15
  T17 --> T15
  agent-delivery_T11["agent-delivery/T11"] --> T15
  T15 --> T16
  owner-channel_T8["owner-channel/T8"] --> T16
```
