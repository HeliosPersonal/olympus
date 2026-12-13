---
id: "T3"
title: "Bind runtimes, models and budget to role policy"
layer: "domain"
deps: ["T2"]
acs: ["AC-04"]
files_hint: ["workflow-authoring/runtime-policy.js", "test/workflow-authoring-runtime-policy.test.js"]
status: "todo"
---
# T3 — Bind runtimes, models and budget to role policy

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W03 AC-04. Prove disappearance, valid replacement, out-of-budget fallback and permission non-escalation for both adapter fixtures. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/workflow-authoring-runtime-policy.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and runtime-policy acceptance fixture passes with the specified proof. Capture actual output and skips.
