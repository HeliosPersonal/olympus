# Clarifications — durable-execution

| Topic | Resolution | State |
|---|---|---|
| Canonical base revision | Resolve the confirmed branch to a fresh SHA before persisting a new run. Replay of a valid key returns the original snapshot. | Delegated design |
| Ambient credentials | Require an isolated checkout, home and tool grants. Test with sentinel credentials. A client without containment stays disabled. | Required before live worker access |
| Operating limits | Use owner-provided limits before enabling live runners. Use deterministic fixture limits in tests. | Live readiness gate |
