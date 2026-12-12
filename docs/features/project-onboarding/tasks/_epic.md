# Epic — Existing repository onboarding

## Goal

Make detected, owner-confirmed and unknown environment facts distinguishable.

## Scope

[Specification](../spec.md) · [Architecture](../sad.md) · [Test plan](../test-plan.md) · [Machine task manifest](../tasks.json)

## Task map

```mermaid
flowchart TD
  T1["Read canonical repository metadata"]
  T2["Normalize candidate delivery evidence"]
  T3["Validate owner binding selections"]
  T4["Persist previews with revision checks"]
  T5["Confirm exactly one registration"]
  T6["Guard onboarding entry points"]
  T7["Add the review and confirmation view"]
  T8["Test the connected onboarding path"]
  T1 --> T2
  T2 --> T4
  T3 --> T5
  T4 --> T5
  T5 --> T6
  T6 --> T7
  T7 --> T8
```

## Tasks

[Open live task tracker](tracker.md). Each card is portable to Codex or Claude Code.

## Risks / Hard rules

External writes remain disabled unless the implementation and live authorization gates pass. Keep task scope, evidence and results separate. Browser views must not execute a proposal on preview.
