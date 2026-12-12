---
status: "draft"
feature_size: "L"
tool: "code"
updated_at: "2026-12-12"
---

# Screens — Provision a starter project

## Source

[UX flows](ux-flows.md) · [Acceptance criteria](spec.md#5-acceptance-criteria). Olympus uses the current React/CSS component set. No separate visual design system is in scope.

## Screens

### SCR-01 — Starter setup

- **Zone:** Project list / New project
- **Interaction:** Enter project brief, accepted starter and target environment set. Show derived namespace and desired-state path.
- **States:** ready, invalid, unavailable, denied
- **Reuse:** New Project dialog, environment rows, select
- **Responsive and accessible:** Keep status, source links and errors visible; allow keyboard focus to return after closing or retrying. Use visible labels and durable server state. On narrow screens, stack choices and retain evidence links.

### SCR-02 — Provision preview and progress

- **Zone:** Project list / New project / Preview
- **Interaction:** Confirm exact private repo and proposed external changes, then show per-step state, retry and links.
- **States:** preview, stale, queued, running, reconcile, retryable, blocked, completed
- **Reuse:** plan preview panel, status tags, audit/evidence links
- **Responsive and accessible:** Keep status, source links and errors visible; allow keyboard focus to return after closing or retrying. Use visible labels and durable server state. On narrow screens, stack choices and retain evidence links.

## New components

Only feature-specific view composition and status mapping. Reuse the portal’s existing primitives.
