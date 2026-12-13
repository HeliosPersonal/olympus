---
id: "T1"
title: "Validate graph topology and sockets"
layer: "domain"
deps: []
acs: ["AC-02"]
files_hint: ["workflow-authoring/typed-graph-validator.js", "test/workflow-authoring-typed-graph-validator.test.js"]
status: "todo"
---
# T1 — Validate graph topology and sockets

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W03 AC-02. Deterministic cycle/socket/join/unreachable diagnostics for fixture permutations. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/workflow-authoring-typed-graph-validator.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and typed-graph-validator acceptance fixture passes with the specified proof. Capture actual output and skips.
