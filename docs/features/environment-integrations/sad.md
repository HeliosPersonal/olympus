---
status: Draft
ticket: W04
feature_size: L
target_surfaces: [web-frontend, backend-service]
---
# Software Architecture Document — Environment and integration administration

## 1. Introduction and goals
Manage stable project bindings and integration capabilities. Give approved identities and agents tightly scoped diagnostics and Infisical operations. Keep production approval tied to effective policy and exact evidence. [Specification](spec.md).

## 2. Constraints
[Helios delivery](../helios-delivery/sad.md), [provisioning](../project-provisioning/sad.md), [production promotion](../production-promotion/sad.md), W01 access and [F02 ownership](../../foundation/deployment-ownership.md). Environment retirement is a metadata transition. It must not destroy provider resources. App or agent identities do not gain access to Azure apply credentials, Kubernetes secrets or unrestricted execution.

## 3. Context and scope
```mermaid
C4Context
Person(owner, "Owner and observer")
System(olympus, "Olympus Environment and integration administration", "Owner commands and read-only scoped projections")
System_Ext(upstream, "Verified project policies and providers")
Rel(owner, olympus, "Edits or reads authorized settings")
Rel(olympus, upstream, "Checks applicable identities, policies and evidence")
```

## 4. Solution strategy
Resolve server-side actor, target revision and effective production class. Revoke expired grants before invoking a provider. Reserve external operations with an idempotency key and compare resource revisions. On an uncertain result, reconcile using provider operation or resource version; if reconciliation cannot distinguish outcomes, stop for review. Approve starter environment/reference creation only under a distinct scoped grant and exact confirmed plan. Record partial status in provisioning and reconcile before retry. Require mutually independent evidence producer and protected deployment identity for production-only. Enforce artifact digest, source, profile, freshness, target policy and no-write producer scope. Send typed evidence kinds to production promotion. Staging-backed pilot operations still consume stagingEvidenceId. Substitute evidence carries scope, evidence ID and revision, policy and target version, exact candidate and expiry. Production promotion owns manual approval and claim.

## 5. Building block view
```mermaid
C4Container
Person(owner, "Owner and observer")
System_Boundary(olympus, "Olympus") {
Container(web, "Project settings and history", "React")
Container(api, "Binding and integration command API", "Service")
ContainerDb(store, "Revisions and audit records", "SQLite pilot baseline")
}
System_Ext(upstream, "Scoped providers and production promotion")
Rel(owner, web, "Uses authorized controls")
Rel(web, api, "Submits intent and reads scoped projections")
Rel(api, store, "Atomically writes revisions and audit")
Rel(api, upstream, "Validates or reconciles scoped inputs")
```

The data and command boundaries are in the [data model](data-model.md) and [OpenAPI](contracts/openapi.yaml). Existing workflow execution and release workers are external consumers. This dossier introduces no standalone privileged worker.

## 6. Runtime view
```mermaid
sequenceDiagram
actor Operator
participant Gate as Operation gateway
participant Journal as Operation journal
participant Adapter as Scoped provider adapter
Operator->>Gate: Request exact operation or confirmed Infisical starter step
alt Wrong target, operation, actor or expired grant
  Gate-->>Operator: Deny before provider call
else Scope verified
  Gate->>Journal: Reserve stable operation key
  Gate->>Adapter: Execute once or reconcile exact prior operation
  alt Ambiguous outcome
    Adapter-->>Gate: Outcome unknown
    Gate->>Journal: Await reconciliation before retry
  else Known outcome
    Adapter-->>Gate: Return safe receipt
    Gate->>Journal: Store redacted outcome without value
  end
  Gate-->>Operator: Return safe status
end
```

[All scenario branches](sequences.md) trace acceptance criteria and failure handling.

## 7. Deployment view
Reuse the project API and web surfaces with a transactionally authoritative store for the initial rollout. Deploy product features only after scoped integration contracts and compatibility fixtures agree. Verify migration and rollback on isolated persistence before enabling new write commands.

## 8. Crosscutting concepts
Authorize each command and projection by project and current role. Persist versioned records and redacted events atomically. Use opaque provider references. Mark missing policy, stale expected revisions and authorization uncertainty before affecting external resources. Integration actions are scoped to the current operation and identity.

## 9. Architecture decisions
| ADR | Status |
|---|---|
| [0001 — Pin environment bindings and grant provider operations separately](adr/0001-pin-environment-bindings-and-grants.md) | Proposed |

## 10. Quality requirements
Denied attempts issue zero provider calls. Test secrets and credential sentinels occur zero times in logs, event payloads, ordinary UI, audit and model input. Mutations check references and commit atomically. Probes carry observed time and validity deadline. [Feature test plan](test-plan.md).

## 11. Risks and open questions
| Owner | Gate before implementation or live activation |
|---|---|
| Platform owner | Verify canonical Kubernetes binding, personal Azure identity and F04–F06 transition evidence before enabling changed live targets. |
| Secrets owner | Verify provider CAS or equivalent reconciliation support and approve a disposable isolated test identity and path before live writes. Keep unsupported preconditions blocked. |
| Release owner | Verify an independent evidence producer, accepted profile, artifact binding and executable fallback before enabling live production-only. Run negative tests through all capable entry points. |

## 12. Glossary
[Workspace glossary](../../../CONTEXT.md) supplies terms. A revision in this dossier is immutable after publication or confirmation. A redacted projection is a role-scoped view and has no command authority.

[Binding and grant authority](contracts/grant-and-binding-authority.md) · [Protected value channel](contracts/secret-value-channel.md) · [Provisioning and promotion handoffs](contracts/provisioning-and-promotion.md)
