---
status: "draft"
feature_size: "M"
updated_at: "2026-12-12"
---

# UX flows — Evidence-backed incident triage

## Platform decisions

Use Olympus desktop and mobile web navigation. Reuse scoped project context, forms, alerts, status tags, modal focus and keyboard navigation. Restore server state on reload. Confirm buttons describe the side effect and remain unavailable where the user cannot act.

## Screen inventory

| ID | Screen | Location | Owner interaction | States | Reused primitives |
|---|---|---|---|---|---|
| SCR-01 | Incident inbox | Monitoring / incidents | Show active filters, evidence status, target and latest observation. Preserve demo labels separate from verified sources. | loading, unavailable, empty, unverified, verified, linked | Monitoring cards, filter controls, status tags |
| SCR-02 | Evidence and task link | Monitoring / incident details | Distinguish source evidence and the version correlation result. Authorized owner can create one linked task from verified evidence. | unverified, verified, review conflict, linked, denied | Evidence detail panels, source links, confirmation and alert |


## Flows

1. **Provider → Service.** Deliver authenticated typed signal.
2. **Service → Store.** Validate target and deduplicate receipt.
3. **Service → Store.** Correlate with authoritative delivery evidence and commit sanitized rollup.
4. **Owner → App.** Inspect incident evidence.
5. **App → Service.** Read scoped summaries.
6. **Service → App.** Show evidence and eligibility.
7. **Owner → App.** Confirm eligible task link.
8. **App → Service.** Submit incident ID and expected revision.
9. **Service → Store.** Atomically create or return the single linked backlog task.

## AC coverage

Use [the screen manifest](screens.md) for user-flow states and [the test plan](test-plan.md#ac-coverage) for all acceptance mapping.
