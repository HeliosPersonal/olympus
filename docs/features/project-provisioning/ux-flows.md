---
status: "draft"
feature_size: "L"
updated_at: "2026-12-12"
---

# UX flows — Provision a starter project

## Platform decisions

Use Olympus desktop and mobile web navigation. Reuse scoped project context, forms, alerts, status tags, modal focus and keyboard navigation. Restore server state on reload. Confirm buttons describe the side effect and remain unavailable where the user cannot act.

## Screen inventory

| ID | Screen | Location | Owner interaction | States | Reused primitives |
|---|---|---|---|---|---|
| SCR-01 | Starter setup | Project list / New project | Enter project brief, accepted starter and target environment set. Show derived namespace and desired-state path. | ready, invalid, unavailable, denied | New Project dialog, environment rows, select |
| SCR-02 | Provision preview and progress | Project list / New project / Preview | Confirm exact private repo and proposed external changes, then show per-step state, retry and links. | preview, stale, queued, running, reconcile, retryable, blocked, completed | plan preview panel, status tags, audit/evidence links |


## Flows

1. **Owner → App.** Enter brief and environment choices.
2. **App → Service.** Build and save read-only plan.
3. **Service → App.** Return exact plan and fingerprint.
4. **Owner → App.** Confirm live starter plan.
5. **App → Service.** Claim the approved plan revision.
6. **Service → Store.** Persist reservation, queued steps and audit.
7. **Worker → Store.** Lease unfinished authorized work.
8. **Worker → Provider.** Reconcile or perform approved private creation and proposal.
9. **Worker → Store.** Persist locators, state and pending project registration.
10. **App → Service.** Read current results and retry reason.
11. **Worker → Provider.** Hand approved candidate to the existing staging lane.
12. **Worker → Store.** Record staging only after matching verified delivery evidence.

## AC coverage

Use [the screen manifest](screens.md) for user-flow states and [the test plan](test-plan.md#ac-coverage) for all acceptance mapping.
