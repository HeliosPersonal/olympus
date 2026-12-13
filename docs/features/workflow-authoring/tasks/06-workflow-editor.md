---
id: "T6"
title: "Deliver keyboard and pointer workflow editing"
layer: "ui"
deps: ["T5"]
acs: ["AC-01"]
files_hint: ["workflow-authoring/workflow-editor.jsx", "tests/workflow-authoring.spec.js"]
status: "todo"
---
# T6 — Deliver keyboard and pointer workflow editing

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W03 AC-01. Exercise pointer/keyboard execution parity, independent coordinates and required join behavior. Replay a durable stage event and verify live-state animation. Reduced motion retains the same readable state, focus and evidence links. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including npx playwright test tests/workflow-authoring.spec.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and workflow-editor acceptance fixture passes with the specified proof. Capture actual output and skips.
