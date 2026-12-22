# Test plan — Owner decision inbox and Telegram control

All listed checks are planned. Record actual commands, results, denied cases and skipped integration checks in the tracker.

| Acceptance | Card | Verification |
|---|---|---|
| AC-01 | [T1](tasks/t1.md) | Run decision_inbox PostgreSQL cases for each item kind, removal in the resolving transaction, observer redaction and cross-project denial. |
| AC-02 | [T2](tasks/t2.md) | Run telegram_binding cases for expired, reused and foreign codes, an unconfirmed binding, an observer, revocation, a group chat and an unknown sender. |
| AC-03 | [T3](tasks/t3.md) | Run the gateway tests against a fake Bot API with a second poller, a crash between commit and update confirmation, duplicate updates, HTTP 429 and 403, message edits and a sentinel secret that must not appear in any sent message. Assert one-minute delivery with a fake clock, a foreign webhook alarm and the low-priority message kinds. |
| AC-04 | [T4](tasks/t4.md) | Run telegram_commands for each command, pause and resume during active claims, cancellation with and without confirmation, audit records and the digest. Add reminder, quiet-hours and locale cases with a fake clock. |
| AC-05 | [T5](tasks/t5.md) | Run telegram_actions for each action, concurrent portal and bot decisions, expired, reused and stale tokens and a portal-only request. Assert that decisions on waiting human steps write one signal and that pause, resume, cancel and retry write none but leave a bot action row, an audit event and a history entry. Add refusals for `/new` and the other portal-only requests, and provenance label cases. |
| AC-06 | [T6](tasks/t6.md) | Run telegram_production with crafted approve, deploy and rollback callbacks, and the telegram-approval Playwright specification from the linked page to a portal approval, including an expired portal session. |
| AC-07 | [T7](tasks/t7.md) | Run cargo test --workspace with the owner_channel_e2e fixture against disposable services. Record the task, run, decision and message IDs and the skipped live Telegram coverage. |
| AC-08 | [T8](tasks/t8.md) | Record the bot settings, the applied revision, one delivered notification, one read command, one pause and resume, a refused foreign account and the disable step, without token or chat values. |
