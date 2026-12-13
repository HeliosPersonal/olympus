# Runtime sequences — Environment and integration administration

## Change or probe a binding · AC-01, AC-02, AC-03

```mermaid
sequenceDiagram
actor Owner
participant API as Administration API
participant Data as Binding inventory
participant Provider as Scoped provider adapter
Owner->>API: Preview target binding and request capability probe
API->>Data: Resolve canonical target, identity and scope
alt Missing scope or revoked grant
  API-->>Owner: Deny before provider call
else Explicit read-only scope
  API->>Provider: Read capability metadata
  Provider-->>API: Return scoped proof or failure
  API-->>Owner: Show scoped status and freshness
end
Owner->>API: Confirm binding revision or request retirement
API->>Data: Atomically check version and active references
Data-->>API: Persist new revision or report blocker
```

## Scoped side effects · AC-03, AC-04, AC-05, AC-07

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

## Production-only eligibility · AC-06

```mermaid
sequenceDiagram
participant Producer as Trusted verification producer
participant App as Policy evaluator
actor Owner
participant CI as Protected production workflow
Producer->>App: Supply exact scope, target, artifact and evidence revision
alt Provenance missing, stale or mismatched
  App-->>Owner: Block production action
else Applicable pre-release evidence
  App-->>Owner: Show exact candidate for manual decision
  Owner->>App: Approve exact promotion
  CI->>App: Claim exact approved operation
  App-->>CI: Authorize only matching claim or deny
end
```
