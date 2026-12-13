---
id: "T3"
title: "Resolve integration grants and record read-only probes"
layer: "ports"
deps: ["T2"]
acs: ["AC-03"]
files_hint: ["environment-integrations/integration-probes.js", "test/environment-integrations-integration-probes.test.js"]
status: "todo"
---
# T3 — Resolve integration grants and record read-only probes

## Outcome and boundaries
Implement the feature seam through the listed files and existing scoped extension points. This is a draft handoff. Confirm repository scope, runtime fixture and prerequisites before any execution. Use synthetic provider and data paths only at this stage.

## Acceptance
W04 AC-03. Cover GitHub, Kubernetes, Infisical and personal Azure fixtures with allowed, expired, restricted, revoked and cross-provider operations. [Specification](../spec.md#5-acceptance-criteria) · [Runtime](../sequences.md) · [Data model](../data-model.md) · [API](../contracts/openapi.yaml).

## Verification
First observe the specific acceptance assertion fail in the synthetic fixture. Record the failing line and correct behavior. Then run the standard build and relevant suite from the verified checkout, including node --test test/environment-integrations-integration-probes.test.js. Record output and explain gated or skipped checks.

## Definition of done
Build passes and integration-probes acceptance fixture passes with the specified proof. Capture actual output and skips.
