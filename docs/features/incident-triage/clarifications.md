# Clarifications — Evidence-backed incident triage

| Topic | Resolution | State |
|---|---|---|
| Authorization to implement | Implement against controlled fixtures and preserve administrator boundaries. | Delegated design |
| Permission to change real resources | Verify provider identity and scope before live actions. This document does not approve any live mutation. | Live readiness gate |
| Project environments | Use explicit scoped inventory. Deployment and Infisical bindings are separate. Missing values remain unknown. | Owner constraint |
| Execution semantics | Require repeatable operation identities, truthful status and evidence in the shared task format. | Delegated design |
| UI access | Observers see permitted summaries. Administrator-only controls require the same rule on the server. | Owner constraint |
