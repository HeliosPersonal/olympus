---
status: Living
updated_at: "2026-12-12"
---

# Design system — Olympus

## Platform posture

Responsive web portal with a dark neutral palette and purple accent. The user selected this palette and deferred the light theme.

## Design tool

Code is the current design source. Use the actual browser and the feature screen manifests to verify changes.

## Token source

[src/styles/style.css](../portal/src/styles/style.css) owns the dark surfaces, typography, spacing, focus and status colors. Use the existing `--panel`, `--line`, `--muted` and `--purple` tokens. Respect `prefers-reduced-motion`.

## Component inventory

| Pattern | Reuse |
|---|---|
| Primary and secondary actions | HeroUI button wrappers and `.btn` styles |
| Headings, containers and evidence | Existing panel, card and list rows |
| Status | Existing textual tags with distinguishable states |
| Configuration | Native labeled controls and shared dialog field patterns |
| Workflow | Existing execution graph and inspector |
| Approval | Exact candidate evidence, status text, and owner action from the task detail |

## Interaction & writing conventions

English is default; strings visible to the user also go through the existing Ukrainian translation helpers. Keep labels aligned across viewport sizes, provide visible keyboard focus and actionable remediation, and expose explicit loading, empty, blocked and stale states. Never imply success using color alone. Validate critical layouts at narrow and desktop widths using the available browser verifier.
