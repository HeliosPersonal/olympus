# Clarifications — helios-delivery

| Topic | Resolution | State |
|---|---|---|
| Staging candidate | Build from a separately authorized nonproduction workflow or entry point. Prove the staging request never queues a production write. | Required before staging |
| External bindings | Check personal Azure backend, separate namespace and test-only Infisical, Telegram and database bindings. | Live readiness gate |
| Portal surface | This package changes infrastructure and CI; staging evidence owns the UI. | UX and screen design N/A for this package |
