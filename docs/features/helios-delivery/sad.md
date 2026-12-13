---
status: Draft
owner: "Olympus delivery lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
target_surfaces: [backend-service, worker]
---

# Software Architecture Document — helios-delivery

## 1. Introduction and goals

Prove access independently and deploy one candidate built by the isolated Constant Learning staging producer to an isolated staging namespace from Helios desired state, with rollout and HTTP readiness evidence. [Canonical spec](spec.md).

## 2. Constraints

GitHub Actions applies Helios desired state. Constant Learning builds and tests the source and publishes the digest. The current production deployment remains intact during the staging pilot.

## 3. Context and scope

The owner, Olympus portal, application repository, Helios repository, GitHub Actions, Kubernetes, Infisical and Azure backend are separate actors or boundaries. Production migration, centralized secret-value access and GitOps-controller adoption are outside this slice. The staging-evidence feature owns the synthetic learner business journey. Olympus backlog execution consumes the resulting evidence in a later slice.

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
  Person(operator, "Release owner")
  System(feature, "Helios Delivery", "Owns the feature-specific policy and durable evidence")
  System_Ext(provider, "GitHub Actions, K3s, Infisical and personal Azure backend")
  Rel(operator, feature, "Requests work or inspects evidence")
  Rel(feature, provider, "Uses a verified trust boundary")
```

## 4. Solution strategy

Use one desired record per project and environment in Helios. Build and test in the application repo. The Helios workflow reads the desired commit and applies only the pinned digest to the authorized namespace. Azure-backed Terraform stays in the infrastructure boundary.

## 5. Building block view

```mermaid
C4Container
  Person(owner, "Release owner")
  System_Boundary(delivery, "Helios delivery") {
    Container(state, "Desired deployment revision", "Git")
    Container(validator, "Delivery record validation and evidence generation", "Backend workflow logic", "Validates candidates and bindings and formats CI receipts")
    Container(ci, "Protected staging workflow", "GitHub Actions")
    Container(evidence, "Delivery evidence", "CI artifact")
  }
  System_Ext(cluster, "Helios K3s")
  System_Ext(olympus, "Olympus staging evidence")
  Rel(owner, state, "Reviews the target and candidate")
  Rel(ci, state, "Reads pinned deployment intent")
  Rel(ci, validator, "Validates intent and generates receipts")
  Rel(ci, cluster, "Applies and observes a scoped target")
  Rel(validator, evidence, "Packages observed rollout and HTTP readiness")
  Rel(olympus, evidence, "Verifies delivery provenance")
```

| Block | Responsibility |
|---|---|
| Olympus portal / service | Own task, operator decision and evidence correlation. |
| Constant Learning repository | Own application code, image build, workload base and app-specific smoke behavior. |
| Helios desired state | Own target namespace and immutable desired release. |
| Backend workflow logic | Validates target and candidate inputs and emits correlated delivery evidence inside CI. |
| GitHub Actions runner | Validate requested inputs and apply only authorized desired state. |
| Kubernetes and Infisical | Bound the runtime workload and configuration. Azure is accessed from the relevant infrastructure operation. |

## 6. Runtime view

A dedicated Constant Learning staging candidate producer builds a digest from an approved non-main ref. It has no production dispatch, deploy credential or repository write authority. The staging owner reviews the desired change. Helios Actions validates the candidate provenance including the staging-only producer workflow identity and pinned source, checks stage bindings, serializes target updates, renders the pinned revision, applies, verifies observed digest and checks the isolated HTTP readiness endpoint. Failures produce evidence without claiming staged verification.

```mermaid
sequenceDiagram
  actor Owner as Release owner
  participant Build as Constant Learning staging producer
  participant Git as Helios desired state
  participant CI as Protected staging workflow
  participant Target as Isolated staging target
  Owner->>Build: Request candidate at authorized non-main revision
  alt Unauthorized revision or failed build
    Build-->>Owner: Return rejection or build failure
  else Candidate built and tested
    Build-->>Owner: Return producer run, source SHA and immutable digest
    Owner->>Git: Review and declare immutable desired revision
    Git->>CI: Deliver desired commit and target binding
    CI->>Build: Verify authoritative producer and digest
    alt Target and provenance verified
      CI->>Target: Reconcile then apply the exact digest
      Target-->>CI: Return observed generation, digest and HTTP readiness
      CI-->>Owner: Publish correlated success or rollout failure
    else Binding, authorization or provenance is missing
      CI-->>Owner: Return blocked evidence before mutation
    end
  end
```

[Sequence and recovery](sequences.md) · [CI evidence contract](contracts/delivery-evidence.md).

## 7. Deployment view

Start with local replay and CI fixtures, then stage in Helios using separate namespace, bot and data. External writes require the intended identity and an explicitly authorized target. Existing production remains on its current delivery path until the controlled transition.

## 8. Crosscutting concepts

No DB changes. Helios stores a versioned target record with projectId, environment, namespace, sourceSha, imageDigest, targetRevision and references to external configuration. CI emits redacted deployment evidence keyed by projectId + environment + desiredCommit + workflowRunId. Evidence carries the source SHA, target revision and producing workflow run ID, along with runId and workflowRevision when initiated by Olympus. A verified outcome additionally carries its observed digest, authoritative target generation and artifact reference. Workload HTTP readiness evidence never substitutes for Olympus smoke.

Internal — no API surface. Read a versioned Git record and publish the CI artifact. Inbound contract is pinned sourceSha/imageDigest + environment and targetRevision. The output schema includes schema version, projectId, environment, namespace, desiredCommit, workflowRunId, producerWorkflowRunId, requested sourceSha and imageDigest, targetRevision, rollout, workload readiness, capturedAt, and the optional observed digest/generation and Olympus correlation pair. See the [CI artifact contract](contracts/delivery-evidence.md).

## 9. Architecture decisions

| ADR | Status |
|---|---|
| [0001 — Use Helios desired state and GitHub Actions for the first live deployment](adr/0001-delivery-boundary.md) | Accepted |

## 10. Quality requirements

Preserve the exact revision on retry. Emit attributable outcomes for every run. Do not fall back to another target or substitute a new artifact at deploy time.

## 11. Risks and technical debt

**Hard rule:** An overlay does not prove a live workload or secret environment. The known Infisical project returned no matching staging environment. Personal Azure backend access is unverified. Keep live writes disabled until configured identities, namespace, secret binding, data, bot and smoke endpoint are verified.

**Owner:** Olympus delivery lead. **Due:** before the affected live workflow is enabled. Use a dedicated staging namespace and explicit target binding. Its final DNS, bot, database and credential references may be decided after preflight. Existing shared infrastructure remains owned by Helios.

## 12. Glossary

- **Desired commit** — Git commit containing the desired deployment record.
- **Observed digest** — runtime image identity confirmed independently of the requested version.
- **Evidence** — redacted outcome or pointer scoped to the specific attempt.
