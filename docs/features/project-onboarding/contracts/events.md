# Audit event contract — Project onboarding

Repository preview, confirm and rescan are request/response operations. The package introduces an internal audit event at confirmed registration, with no external broker or subscription contract.

| Event | Producer and transaction | Scope |
|---|---|---|
| `onboarding.registration.confirmed.v1` | Onboarding appends one audit event in the same transaction that creates or attaches the confirmed registration and advances workspace revision. | Stable event ID, workspace and project, actor subject reference, provider repository identity, preview ID, confirmed workspace revision, occurrence time and correlation ID. |

An identical confirm replay returns the original registration and event identity. Stale or denied confirms do not emit a successful registration event. Consumers use the workspace audit read projection and check current scope. Records exclude raw provider payloads and credential values. [SAD](../sad.md) · [API](openapi.yaml) · [Tests](../test-plan.md)
