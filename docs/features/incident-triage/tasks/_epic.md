# Epic — Evidence-backed incident triage

## Goal

Make verified signals and uncertain hypotheses distinguishable to operators.

## Scope

[Specification](../spec.md) · [Architecture](../sad.md) · [Test plan](../test-plan.md) · [Machine task manifest](../tasks.json)

## Task map

```mermaid
flowchart TD
  T1["Normalize and validate a typed signal"]
  T2["Guard ingestion and evidence scope"]
  T3["Persist monotonic signal deduplication"]
  T4["Corroborate version and evidence freshness"]
  T5["Create one linked backlog item"]
  T6["Expose guarded incident actions"]
  T7["Build the real incident review states"]
  T8["Prove cross-scope and replay behavior"]
  T1 --> T2
  T1 --> T3
  T2 --> T4
  T3 --> T4
  T4 --> T5
  T5 --> T6
  T6 --> T7
  T7 --> T8
```

## Tasks

[Open live task tracker](tracker.md). Each card is portable to Codex or Claude Code.

## Risks / Hard rules

External writes remain disabled unless the implementation and live authorization gates pass. Keep task scope, evidence and results separate. Browser views must not execute a proposal on preview.
