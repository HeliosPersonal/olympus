---
status: draft
---

# UX flows — production promotion

## Platform decisions

Reuse the task inspector, evidence links and status tags. Owner actions are keyboard accessible. Observer mode displays permitted evidence and decisions.

## Screen inventory

| Screen | Entry | States |
|---|---|---|
| SCR-01 Release approval | Task deployment timeline | Blocked, ready, stale, rejected, approved, applying, verified, inconclusive |

## Flows

1. Open a task's production timeline. If prerequisite evidence is absent or stale, show the unmet requirement and the relevant evidence link. Leave approval unavailable.
2. With current evidence, inspect the candidate, target, exact digest and required evidence. Approve or reject. Reject records a reason without entering dispatch. A stale response refreshes details without reusing the old click.
3. Watch the released version and observation status. Link inconclusive observation or regression to its finding and show the next authorized action.

## AC coverage

- AC-01–AC-03 cover candidate identity, durable decision and the owner/observer interaction.
- AC-04–AC-05 cross the system boundary after a decision. Show blocked authority or legacy verification outcomes in the same timeline; the checks run in CI.
- AC-06–AC-08 cover production observation, rehearsal and live handover. Review states expose their evidence or a clear blocked/inconclusive result.
