# Clarifications — production-promotion

| Topic | Resolution | State |
|---|---|---|
| Exact authorization | An owner decision binds candidate, target, request and evidence version; CI obtains that proof from a trusted authority. | Owner constraint and delegated design |
| Evidence order | Constant Learning production requires a verified staging result first. Production-only projects need an explicitly implemented and verified route; missing evidence fails closed. | Pilot scope |
| Legacy rollout path | Identify every deployment entry point and prove an unapproved version cannot use any of them. | Live readiness gate |
