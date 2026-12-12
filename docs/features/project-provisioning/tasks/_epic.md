# Epic — Provision a starter project

## Goal

Show the complete execution plan before any external write.

## Scope

[Specification](../spec.md) · [Architecture](../sad.md) · [Test plan](../test-plan.md) · [Machine task manifest](../tasks.json)

## Task map

```mermaid
flowchart TD
  T1["Resolve one versioned starter fixture"]
  T2["Validate safe planned resource identities"]
  T3["Persist a read-only immutable preview"]
  T4["Guard and confirm a current plan"]
  T5["Reconcile private repository creation"]
  T6["Propose Helios placement and register"]
  T7["Show preview and resumable progress"]
  T8["Exercise an authorized dry run end to end"]
  T9["Hand off the first approved staging rollout"]
  T1 --> T3
  T2 --> T3
  T3 --> T4
  T4 --> T5
  T5 --> T6
  T4 --> T7
  T6 --> T7
  T7 --> T8
  T6 --> T9
  T8 --> T9
```

## Tasks

[Open live task tracker](tracker.md). Each card is portable to Codex or Claude Code.

## Risks / Hard rules

External writes remain disabled unless the implementation and live authorization gates pass. Keep task scope, evidence and results separate. Browser views must not execute a proposal on preview.
