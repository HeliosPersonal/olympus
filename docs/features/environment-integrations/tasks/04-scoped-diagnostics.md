---
id: "T4"
title: "Expose scoped diagnostics and redacted administration"
layer: "ports"
deps: ["T3"]
acs: ["AC-04"]
files_hint: ["environment-integrations/scoped-diagnostics.js", "test/environment-integrations-scoped-diagnostics.test.js"]
status: "todo"
---
# T4 — Expose scoped diagnostics and redacted administration

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-04. Exercise allowed diagnostic, wrong namespace, Kubernetes secrets and exec denial, observer API and evidence redaction. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/environment-integrations-scoped-diagnostics.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and scoped-diagnostics acceptance fixture passes with the specified proof. Capture actual output and skips.
