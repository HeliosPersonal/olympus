# Clarifications — Workspace identity

The browser contract retains the existing `gf_session` wire name. The live identity layer checks its own server-side session state and current membership. Fixture-issued session tokens are valid only in the fixture runtime.

| Decision | State and source | Effect or ownership |
|---|---|---|
| Bootstrap requires explicit issuer and stable verified subject | Established by [W01](../../product-workstreams.md#w01--identity-and-workspace-access) | Concurrent bootstrap validates against one atomic workspace owner record. Missing configuration blocks live bootstrap. |
| Observer preference stays browser-local | Established by W01 | No generalized observer setting write permission. Owner role management is scoped to the current workspace. |
| Additional owner or automatic sign-up | Excluded from W01 | Initial implementation supports owner-managed observer membership. Workflow grants and provider roles stay separate. |
| Identity-bound enrollment | Proposed design | Owner supplies the verified subject through an approved out-of-band enrollment flow. Unregistered login returns a redacted unauthorized result; no public subject enumeration. Owner and architect validate an onboarding rehearsal before permitting live observers. |
| Live provider and cookies | Open | Operator confirms Google client and issuer configuration, exact HTTPS callback, approved accounts, session signing/storage configuration and cookie behavior before a live test. The dry path uses only a deterministic OIDC fixture. |
| Session timeouts, audit retention and recovery | Open | Owner reviews security policy and recovery drill before enabling a real account. Fixture durations and synthetic audit retention validate semantics only. |
