# Operations and usage clarifications

- A source can be configured, stale, unknown, healthy or unhealthy independently of an app release. Display evidence state rather than treating an absent source as healthy.
- Incident identity, write authorization and remediation task creation stay with incident triage. The dashboard reads and links the current outcome.
- Missing price or usage has unknown cost. Measured zero is distinguishable. Use one reported currency or show separated subtotals by currency.
- The cost ledger distinguishes provider-billed amounts from price estimates based on tokens. A retry is a separate attempt, and transport retries for the same report are deduplicated.
- Before live rollout, measure clock skew, out-of-order input, saturation, storage and data retention with synthetic and redacted real fixtures.
