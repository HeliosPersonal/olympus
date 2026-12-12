---
status: "draft"
feature_size: "M"
tool: "code"
updated_at: "2026-12-12"
---

# Screens — Existing repository onboarding

## Source

[UX flows](ux-flows.md) · [Acceptance criteria](spec.md#5-acceptance-criteria). Olympus uses the current React/CSS component set. No separate visual design system is in scope.

## Screens

### SCR-01 — New project chooser

- **Zone:** Project list / Import existing
- **Interaction:** Select the repository owner and name or reopen an authorized prior preview. Use known workspace/repository capability checks.
- **States:** pending, ready, invalid, unavailable, denied
- **Reuse:** New Project dialog, type selector, scoped form
- **Responsive and accessible:** Keep status, source links and errors visible; allow keyboard focus to return after closing or retrying. Use visible labels and durable server state. On narrow screens, stack choices and retain evidence links.

### SCR-02 — Import review

- **Zone:** Project list / Import / Review
- **Interaction:** Show pinned SHA, evidence locator, candidate and existing approved values, editable environment rows and a confirm button. Mark unresolved entries clearly.
- **States:** loading, review, stale, duplicate, confirmed, unavailable
- **Reuse:** forms, diff/stat blocks, environment rows, Audit and status tags
- **Responsive and accessible:** Keep status, source links and errors visible; allow keyboard focus to return after closing or retrying. Use visible labels and durable server state. On narrow screens, stack choices and retain evidence links.

## New components

Only feature-specific view composition and status mapping. Reuse the portal’s existing primitives.
