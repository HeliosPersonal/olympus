---
status: "draft"
feature_size: "M"
tool: "code"
updated_at: "2026-12-12"
---

# Screens — Evidence-backed incident triage

## Source

[UX flows](ux-flows.md) · [Acceptance criteria](spec.md#5-acceptance-criteria). Olympus uses the current React/CSS component set. No separate visual design system is in scope.

## Screens

### SCR-01 — Incident inbox

- **Zone:** Monitoring / incidents
- **Interaction:** Show active filters, evidence status, target and latest observation. Preserve demo labels separate from verified sources.
- **States:** loading, unavailable, empty, unverified, verified, linked
- **Reuse:** Monitoring cards, filter controls, status tags
- **Responsive and accessible:** Keep status, source links and errors visible; allow keyboard focus to return after closing or retrying. Use visible labels and durable server state. On narrow screens, stack choices and retain evidence links.

### SCR-02 — Evidence and task link

- **Zone:** Monitoring / incident details
- **Interaction:** Distinguish source evidence and the version correlation result. Authorized owner can create one linked task from verified evidence.
- **States:** unverified, verified, review conflict, linked, denied
- **Reuse:** Evidence detail panels, source links, confirmation and alert
- **Responsive and accessible:** Keep status, source links and errors visible; allow keyboard focus to return after closing or retrying. Use visible labels and durable server state. On narrow screens, stack choices and retain evidence links.

## New components

Only feature-specific view composition and status mapping. Reuse the portal’s existing primitives.
