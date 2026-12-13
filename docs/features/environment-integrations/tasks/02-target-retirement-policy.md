---
id: "T2"
title: "Fence active target changes and protect production class"
layer: "domain"
deps: ["T1"]
acs: ["AC-02"]
files_hint: ["environment-integrations/target-retirement-policy.js", "test/environment-integrations-target-retirement-policy.test.js"]
status: "todo"
---
# T2 — Fence active target changes and protect production class

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-02. Race retirement with a run or promotion claim; keep old records and preserve class under rename. Use guarded proposal ownership, project matching and expiry. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/environment-integrations-target-retirement-policy.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and target-retirement-policy acceptance fixture passes with the specified proof. Capture actual output and skips.
