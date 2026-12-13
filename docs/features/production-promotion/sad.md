---
status: Draft
owner: "Olympus release lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
target_surfaces: [backend-service, web-frontend, worker]
---

# Software Architecture Document — production-promotion

## 1. Introduction and goals

Require human approval for the exact staged candidate and current destination. Enforce the gate on every supported production entry point. Correlate CI and post-release observation with the same task, digest and target, and emit a linked finding when necessary. [Canonical spec](spec.md).

## 2. Constraints

The live pilot is Constant Learning. Helios owns desired deployment state, GitHub Actions applies it and production requires manual approval. Preserve existing production until the owner authorizes a reviewed transition. Dispatch fields are requests, never authorization proof.

## 3. Context and scope

The owner, Olympus portal, application repository, Helios repository, GitHub Actions, Kubernetes, Infisical and Azure backend are separate actors or boundaries. Automatic approval, autonomous rollback, migration of other applications and read access to secret values are outside this slice. Constant Learning pilot production requires a staging dependency before its manual gate. The environment selector still supports staging-only and production-only. A production-only workflow can validate configuration and rehearse; actual production writes remain disabled until a separately implemented equivalent pre-release verification policy succeeds, with manual approval still required.

```mermaid
flowchart LR
  Owner[Owner] --> Olympus[Olympus]
  Olympus --> Git[Helios Git]
  App[Constant Learning Git] --> CI[GitHub Actions]
  Git --> CI
  CI --> Cluster[Helios K3s]
  CI --> Evidence[CI evidence]
  Evidence --> Olympus
```


```mermaid
C4Context
  Person(operator, "Production approver and observer")
  System(feature, "Production Promotion", "Owns the feature-specific policy and durable evidence")
  System_Ext(provider, "Protected GitHub workflow and production observation provider")
  Rel(operator, feature, "Requests work or inspects evidence")
  Rel(feature, provider, "Uses a verified trust boundary")
```

## 4. Solution strategy

Olympus records an authenticated manual decision, GitHub Actions verifies the exact approved desired change before applying, and production observation correlates to the same candidate. Legacy write authority is gated or removed during the explicitly authorized transition.

## 5. Building block view

```mermaid
C4Container
  Person(owner, "Production approver")
  System_Boundary(olympus, "Olympus release authority") {
    Container(ui, "Promotion evidence and approval view", "React", "Shows the exact candidate, upstream proof, decision and outcome")
    Container(api, "Decision and CI claim API", "Node")
    ContainerDb(store, "Approval and dispatch records", "SQLite")
    Container(worker, "Post-release observer", "Worker")
  }
  System_Ext(ci, "Protected GitHub workflow")
  System_Ext(target, "Production and telemetry")
  Rel(owner, ui, "Reviews, approves or rejects the exact candidate")
  Rel(ui, api, "Reads scoped evidence and submits owner decision")
  Rel(api, store, "Records decision and atomic claim")
  Rel(ci, api, "Authenticates and claims one authorized operation")
  Rel(ci, target, "Deploys after claim")
  Rel(worker, target, "Observes the deployed version")
  Rel(worker, store, "Records outcome or finding")
```

| Block | Responsibility |
|---|---|
| Olympus portal / service | Own task, operator decision and evidence correlation. |
| Constant Learning repository | Own application code, image build, workload base and app-specific smoke behavior. |
| Helios desired state | Own target namespace and immutable desired release. |
| GitHub Actions runner | Validate requested inputs and apply only authorized desired state. |
| Kubernetes and Infisical | Bound the runtime workload and configuration. Azure is accessed from the relevant infrastructure operation. |

## 6. Runtime view

Before enabling production, validate that the dependency graph has a prior applicable staging verification gate for this pilot. Reject missing proof or production-before-staging with an actionable diagnostic. A workflow with no production target still runs its selected staging targets; a production-only workflow has no deploy authority until equivalent pre-release verification is implemented and explicitly enabled. Show the staged evidence and manifest candidate. Approval pins projectId, runId, sourceSha, imageDigest, stagingEvidenceId, staging targetRevision, production targetRevision and the approved promotion identifier; before deployment the protected workflow authenticates to the Olympus authority and uses a claim port to validate the exact desiredCommit and authorize a single execution; retry succeeds only for the already-bound operation identity. Serialize and deduplicate by candidate and target. Record observed digest and the bounded observation result. On missing signals, surface a finding with an inconclusive state.

```mermaid
sequenceDiagram
  actor Owner
  participant UI as Promotion view
  participant API as Olympus decision and claim API
  participant CI as Protected production workflow
  participant Target as Production target
  participant Worker as Post-release observer
  Owner->>UI: Review and decide on the exact candidate
  UI->>API: Submit decision against canonical evidence revision
  alt Authorized approval and applicable proof
    API->>API: Append decision and reserve exact promotion
    API->>CI: Dispatch reserved operation identity and desired revision
    CI->>API: Authenticate and claim exact operation
    alt Matching claim
      API-->>CI: Return immutable approved tuple
      CI->>Target: Apply only the approved digest
      Target-->>Worker: Provide observed version and scoped telemetry
      Worker->>API: Record bounded outcome or inconclusive finding
    else Unauthorized, stale or conflicting claim
      API-->>CI: Deny before protected write
    end
  else Rejected candidate, stale evidence or missing policy
    API-->>UI: Record decision or return blocked state
  end
```

[Sequence and recovery](sequences.md).

## 7. Deployment view

Start with local replay and CI fixtures, then stage in Helios using separate namespace, bot and data. External writes require the intended identity and an explicitly authorized target. Existing production remains on its current delivery path until the controlled transition.

## 8. Crosscutting concepts

Persist append-only approval events with runId, projectId, actor, decision, sourceSha, imageDigest, stagingEvidenceId, stagingTargetRevision, productionTargetRevision, promotionId and timestamp. Use uniqueness constraints for one dispatch per promotionId. Observation inputs retain runId, workflowRunId, desiredCommit, observedDigest, startedAt, endedAt, status and evidence refs. Deduplicate findings by runId + fingerprint.

Use the authenticated Olympus workspace service and CI dispatch adapter. Approval operation requires runId, candidate revision and decision; server resolves canonical candidate and actor. Deny missing authorization, stale candidate or existing conflicting promotion. CI consumes immutable desiredCommit and promotion ID; observation produces redacted release evidence. The protected CI authority calls an authenticated atomic claim operation with promotionId, operationKey, and exact desired context. A successful claim returns only the approved tuple or idempotently replays for the same operation. Resolve workflow authority from authentication, never dispatch inputs. Fixture credentials are used for dry integration; live identity provisioning and transport verification are separate gates.

[Data model](data-model.md) · [Approval and CI claim contract](contracts/openapi.yaml).

## 9. Architecture decisions

| ADR | Status |
|---|---|
| [0001 — Bind approval to the staged digest and enforce it before production writes](adr/0001-delivery-boundary.md) | Accepted |

## 10. Quality requirements

Preserve the exact revision on retry. Emit attributable outcomes for every run. Do not fall back to another target or substitute a new artifact at deploy time.

## 11. Risks and technical debt

**Hard rule:** The current app workflow can deploy on a push to main. An Olympus UI approval alone would leave that path open. Enforce approval before the production write at the trusted deployment boundary and retire or gate every legacy write path before any live cutover.

**Owner:** Olympus delivery lead. **Due:** before the affected live workflow is enabled. Production gate is proposed as repository protection plus a verified workflow-side approval check. Exact GitHub settings and identity mechanism depend on the verified organization and runner configuration. Select and test a dedicated protected-workflow identity and trusted transport before live promotion.

## 12. Glossary

- **Desired commit** — Git commit containing the desired deployment record.
- **Observed digest** — runtime image identity confirmed independently of the requested version.
- **Evidence** — redacted outcome or pointer scoped to the specific attempt.
