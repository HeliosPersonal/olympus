---
status: "draft"
feature_size: "M"
updated_at: "2026-12-12"
---

# UX flows — Existing repository onboarding

## Platform decisions

Use Olympus desktop and mobile web navigation. Reuse scoped project context, forms, alerts, status tags, modal focus and keyboard navigation. Restore server state on reload. Confirm buttons describe the side effect and remain unavailable where the user cannot act.

## Screen inventory

| ID | Screen | Location | Owner interaction | States | Reused primitives |
|---|---|---|---|---|---|
| SCR-01 | New project chooser | Project list / Import existing | Select the repository owner and name or reopen an authorized prior preview. Use known workspace/repository capability checks. | pending, ready, invalid, unavailable, denied | New Project dialog, type selector, scoped form |
| SCR-02 | Import review | Project list / Import / Review | Show pinned SHA, evidence locator, candidate and existing approved values, editable environment rows and a confirm button. Mark unresolved entries clearly. | loading, review, stale, duplicate, confirmed, unavailable | forms, diff/stat blocks, environment rows, Audit and status tags |


## Flows

1. **Owner → App.** Open import and select repository.
2. **App → Service.** Request read-only preview.
3. **Service → Provider.** Resolve authoritative repository ID and tracked revision.
4. **Provider → Service.** Return scoped metadata.
5. **Service → App.** Return immutable review or retryable status.
6. **Owner → App.** Review bindings and confirm.
7. **App → Service.** Confirm preview against workspace version.
8. **Service → Store.** Atomically register once and audit.
9. **Service → App.** Show registered project or review conflict.

## AC coverage

Use [the screen manifest](screens.md) for user-flow states and [the test plan](test-plan.md#ac-coverage) for all acceptance mapping.
