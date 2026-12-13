---
id: "T7"
title: "Deliver environment and integration administration views"
layer: "ui"
deps: ["T6"]
acs: ["AC-01", "AC-02", "AC-03", "AC-04", "AC-05", "AC-06", "AC-07"]
files_hint: ["environment-integrations/environment-admin-ui.jsx", "tests/environment-integrations.spec.js"]
status: "todo"
---
# T7 — Deliver environment and integration administration views

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-01; AC-02; AC-03; AC-04; AC-05; AC-06; AC-07. Cover view roles, stale probes, blocked retirement, denied operations and distinct approval in responsive keyboard browser fixtures. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including npx playwright test tests/environment-integrations.spec.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and environment-admin-ui acceptance fixture passes with the specified proof. Capture actual output and skips.
