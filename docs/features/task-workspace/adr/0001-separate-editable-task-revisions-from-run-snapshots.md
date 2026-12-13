# ADR 0001 — Separate editable task revisions from run snapshots

Status: Proposed design. [W02](../../../product-workstreams.md#w02--task-workspace-and-evidence-navigation) establishes that edits during a run preserve its existing scope. The canonical Start contract needs additive task-revision alignment before implementation.

## Context

Owners need to correct a backlog item while a prior run still produces artifacts. Both interpretations of the task must remain explainable under retries, production approval and evidence review.

## Decision

Append immutable task revisions under a stable project-scoped task ID. Pin the selected revision as part of the one canonical durable Start operation. A run uses the selected revision for execution and artifacts, while the task UI can show later revisions. Readiness is projected only from applicable release evidence. Legacy objects are referenced as rehearsal data with stable original identity.

## Alternatives and consequences

Rejecting edits until completion simplifies writes at the cost of blocking task upkeep during a long run. A mutable-only task with copied input inside each runner fragments history and makes common evidence links ambiguous. The proposed model requires concurrency and idempotency checks at the task/run boundary as well as a migration preserving legacy data. The execution owner and workspace owner must jointly align the additive API and the transaction's fence. [Runtime](../sequences.md) · [Test plan](../test-plan.md)
