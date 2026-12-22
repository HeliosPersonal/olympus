# Epic — Owner decision inbox and Telegram control

Show the owner every pending decision in one portal inbox and let the owner follow and steer runs from a Telegram bot, while production and rollback approval stay in the portal.

Cross-package prerequisite: **agent-delivery/T10**. Follow the [serial implementation order](../../../implementation-plan.md#one-task-at-a-time).

[Spec](../spec.md) · [Architecture](../sad.md) · [Verification](../test-plan.md) · [Progress](tracker.md)

```mermaid
flowchart LR
  T1
  T1 --> T2
  T2 --> T3
  T3 --> T4
  T4 --> T5
  T5 --> T6
  constant-learning-poc_T5["constant-learning-poc/T5"] --> T6
  T5 --> T7
  T7 --> T8
  T6 --> T8
  constant-learning-poc_T12["constant-learning-poc/T12"] --> T8
```
