---
status: "Draft"
owner: "Olympus delivery lead"
reviewers: ["Independent reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
target_surfaces: ["backend-service", "web-frontend", "worker"]
---

# Software Architecture Document — staging-evidence

## 1. Introduction and goals

Turn a first-class Olympus task into a coherent staging record suitable for owner review and later exact-artifact promotion.

## 2. Constraints

Deploy through the existing GitHub Actions integration using desired state in Helios. Olympus consumes authenticated release evidence and uses project/target bindings. No direct writes from CLI agents.

## 3. Context and scope

The deployment worker records intent and a workflow-run reference. An evidence verification service compares CI and observed target digest. Staging smoke and observation append to the run. The task card presents the verified result and audit trail.


```mermaid
C4Context
  Person(operator, "Task owner and observer")
  System(feature, "Staging Evidence", "Owns the feature-specific policy and durable evidence")
  System_Ext(provider, "Protected delivery CI, staging target and telemetry source")
  Rel(operator, feature, "Requests work or inspects evidence")
  Rel(feature, provider, "Uses a verified trust boundary")
```

```mermaid
C4Container
  Person(owner, "Owner and observer")
  System_Boundary(olympus, "Olympus staging evidence") {
    Container(intake, "Delivery intake and projection API", "Node")
    Container(worker, "Smoke and observation worker", "Worker")
    ContainerDb(store, "Pinned evidence and verdict", "SQLite")
  }
  System_Ext(ci, "Protected CI")
  System_Ext(target, "Staging and telemetry")
  Rel(ci, intake, "Reports verified provenance")
  Rel(owner, intake, "Views authorized evidence")
  Rel(intake, store, "Stores correlated delivery")
  Rel(worker, target, "Checks smoke and target generation")
  Rel(worker, store, "Writes a version-bound verdict")
```

## 4. Solution strategy

Consume a four-stage evidence flow: correlated CI completion, digest-qualified rollout, staging-specific functional smoke, then bounded observation. A policy evaluator has pending, ready, blocked and inconclusive terminal outputs. A ready decision becomes an immutable StagingEvidence record referenced by production approval.

## 5. Building block view

A delivery adapter initiates or observes authorized GitHub Actions. A reconciler reads external outcomes by operation key. A smoke collector records scenario assertions. An observation collector uses a redacted telemetry adapter. A verdict reducer updates evidence and task projection atomically.

## 6. Runtime view

Pin candidate, requested desiredCommit, dispatch key and target revision. Authenticate the expected workflow; compare envelope project, environment, namespace, sourceSha, imageDigest, desiredCommit, workflowRunId, producerWorkflowRunId and targetRevision to the verified operation. Keep its redacted projection separate. Run the pinned project smoke profile against the verified digest and target generation. Compare authoritative generation at window start, during sampling and before committing the verdict; missing proof or takeover denies ready and appends a finding.

## 7. Deployment view

Run Olympus verification in its scoped worker. Deploy application to dedicated Constant Learning staging via Helios pipeline. Use dedicated non-production test identities and a scoped observation client. CI fixture adapter supports local without external services.

## 8. Crosscutting concepts

Deduplicate webhook/delivery events but confirm against trusted GitHub and observed rollout evidence. Verification is rerunnable under new StagingEvidence IDs and never rewrites older evidence. Findings carry run, step, severity, state, evidence and attempt refs.

## 9. Architecture decisions

See ADR 0001 for digest-based evidence and bounded observation. The production gate consumes a stagingEvidenceId; production permissions remain outside this feature.

## 10. Quality requirements

Explicitly test healthy, wrong digest, missing smoke, telemetry timeout and superseded revision. Tenant boundary and inputs are checked before reading evidence. Never infer pass from missing telemetry.

## 11. Risks and technical debt

Observation semantics depend on available telemetry signals. If trusted signal coverage cannot be validated, mark inconclusive. Keep pilot evidence redaction verifiable on fixture data and reserve retention policy tuning for actual measured usage.

## 12. Glossary

ReleaseTarget pins intended workload. DeliveryEvidence is the read-only verified CI/deployment correlation. StagingEvidence pins a verdict and its immutable sources for the production reviewer.

Working inputs: [Data model](data-model.md) · [Versioned contract](contracts/interface.md) · [OpenAPI](contracts/openapi.yaml) · [Sequences](sequences.md) · [UI flows](ux-flows.md) · [Screens](screens.md)
