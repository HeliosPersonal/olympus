# Data model — Environment and integration administration

| Record | Identity and invariants |
|---|---|
| Environment | Scoped workspace/project/environment stable ID, mutable label, lifecycle and active revision pointer. |
| Target revision | Immutable canonical cluster and namespace, workload/ingress references, provider bindings, verified protection class, policy revision and evidence ref. |
| Connection revision | Provider enum, canonical instance and opaque credential server reference, scope and grant source. Public projections omit private identifiers and credentials. |
| Capability grant | Owner identity or workload subject plus scoped role and task/run/attempt when agent-issued, exact project/env/target revision, provider, operation, resource and expiry/revocation. Recheck active attempt lease. Match canonical path segments or namespace equality. |
| Binding proposal | Workspace and project, scoped proposer, resolved environment/protection, expected revision, target fingerprint and expiry. Confirm only against unchanged verified scope. |
| Starter operation | Confirmed plan revision, step key, separately approved scope, canonical environment/reference locators, and sanitized partial state. |
| Probe receipt | Tested capability, protected status, checked-at, expires-at and verified evidence. No credential material. |
| Operation | Scoped request key, expected version, canonical operation and resource reference, phase, actor, redacted receipt and explicit unresolved state. No persisted secret values or hashes. |
| Equivalent receipt | Workspace/project/environment and target revision, authenticated independent producer and run, source SHA, artifact digest, evidence ID and revision, profile, policy revision, test evidence, issue and expiry. No release authority. |

## Persistence and compatibility
Do not infer production class or reassign legacy state keys. Map known bindings after identity verification, mark unresolved otherwise, and retain every historical target revision. Retirement atomically checks active references and retains audit.

[Binding and grant authority](contracts/grant-and-binding-authority.md) · [Protected value channel](contracts/secret-value-channel.md) · [Provisioning and promotion handoffs](contracts/provisioning-and-promotion.md)

[Staged SQLite up](migrations/01_create_environment_integrations.up.sql) · [Staged SQLite down](migrations/01_create_environment_integrations.down.sql)

Binding revision scope links connections, grants, operation journals and equivalent-evidence records. Unique keys guard replay of binding changes, provider operations and starter steps. Request fingerprints contain canonical non-secret metadata only. The protected value gateway keeps value-handle identity and consumption separate. The application still owns actor and expiry checks, run and claim fences, effective protection, actual provider versions and independent proof provenance. No credentials, protected transfer values or value hashes are stored by this migration.
