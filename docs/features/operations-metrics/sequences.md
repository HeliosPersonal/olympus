# Sequences — Operations and usage

## Coverage and investigation

```mermaid
sequenceDiagram
  participant Collector
  participant Intake
  participant Store
  participant Projection
  participant Incident
  participant Viewer
  Collector->>Intake: Scoped record with source and stable event ID
  alt AC-03 unauthorized, malformed or cross-project
    Intake-->>Collector: Deny or quarantine without copying raw evidence
  else AC-01 attributable
    Intake->>Store: Redact and append by event identity
    Projection->>Store: Reconcile roster, window and version
    alt AC-02 late, missing or inconclusive
      Projection-->>Viewer: Publish coverage and reason for uncertainty
    else AC-04 confirmed signal
      Projection->>Incident: Resolve incident by scoped evidence ID
      Incident-->>Projection: Existing incident, linked task if authorized
      Projection-->>Viewer: Show confirmed evidence and hypotheses separately
    end
  end
```

## Usage and reconciliation

```mermaid
sequenceDiagram
  participant Runtime
  participant Usage
  participant Ledger
  participant Viewer
  Runtime->>Usage: AC-05 attempt identity, usage and reported cost
  alt Report already recorded
    Usage-->>Runtime: Return original receipt
  else New report
    Usage->>Ledger: Append billed input, fixed-price estimate or unknown
  end
  Viewer->>Usage: AC-06 scoped totals for task/project and bounded period
  Usage->>Ledger: Read events and recorded pricing references
  Usage-->>Viewer: Totals, currencies, missing entries and cursor
```

US-01 maps to AC-01 and AC-02. US-02 maps to AC-03 and AC-04. US-03 maps to AC-05 and AC-06.
