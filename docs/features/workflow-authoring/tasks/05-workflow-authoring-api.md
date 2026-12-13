---
id: "T5"
title: "Authorize draft and version endpoints"
layer: "ports"
deps: ["T4"]
acs: ["AC-06"]
files_hint: ["workflow-authoring/workflow-authoring-api.js", "test/workflow-authoring-workflow-authoring-api.test.js"]
status: "todo"
---
# T5 — Authorize draft and version endpoints

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W03 AC-06. Test observer, expired session and foreign-project actions against every direct endpoint. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/workflow-authoring-workflow-authoring-api.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and workflow-authoring-api acceptance fixture passes with the specified proof. Capture actual output and skips.
