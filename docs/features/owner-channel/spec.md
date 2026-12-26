---
status: Draft
authority: ARCH-01–42
---

# Specification — Owner decision inbox and Telegram control

## 1. Context

Show the owner every pending decision in one portal inbox and let the owner follow and steer runs from a Telegram bot, while production and rollback approval stay in the portal.

## 2. Scope

Execute this package through the [active queue](../../implementation-plan.md). The [owner decisions](../../architecture-decisions.md) and the [Telegram control design](../../telegram-control.md) define the baseline.

## 3. Boundaries

All cards use a fake Bot API. Live use needs a bot created by the owner, its token stored in Infisical and the owner's Telegram two-step password. The bot cannot approve, deploy or roll back production. Messages never carry code, logs, secrets or customer data.

## 4. User stories

### US-01

As the Olympus owner, I want to follow and steer my runs from Telegram while production approval stays in the portal so that work continues when I am away from the laptop.

## 5. Acceptance criteria

### AC-01 — Derive the decision inbox from waiting steps

Project each waiting `human` step, blocked run, parked quota and pending production decision into one inbox item with kind, project, task, run, reason, deadline and permitted actions. Items derive from execution state, so resolving the step removes its item in the same transaction. Observers see a redacted read-only inbox. The portal lists, filters and deep-links items.

### AC-02 — Bind and revoke the owner's Telegram identity

The portal issues a single-use code that expires after ten minutes. `/start <code>` in a private chat records the Telegram user and chat IDs as pending, and the binding becomes active only after the owner confirms it in the portal. Only the owner role can bind. Revocation from the portal or `/unlink` applies from the next update. Updates from any other user, chat or group get no reply and change no state.

### AC-03 — Run the polling gateway with outbox delivery

A single `olympus-telegram` process long-polls the Bot API as one replica that is replaced with strategy `Recreate`, and a second poller is reported from HTTP 409. It confirms an update only after its command commits and treats a repeated update ID as a no-op. It drains notification rows from the shared outbox, records message IDs and edits each message as its decision changes. It waits for `retry_after` on HTTP 429 and marks the channel unavailable on HTTP 403. It calls the Olympus API with its own owner-channel identity and has no database write access. Messages contain titles, states, identifiers and portal links only. Agent text is plain, truncated and sent without a parse mode. Deliver a high-priority message within one minute of the decision. Check `getWebhookInfo` at start and periodically, and alarm on a foreign webhook or a polling conflict. Send low-priority messages for a finished task, an opened pull request and a failed CI check.

### AC-04 — Answer read and risk-reducing commands

`/inbox`, `/status <task>`, `/runs`, `/quota` and `/usage` return scoped summaries. `/pause` sets the shared Job cap to zero and `/resume` restores it. The portal can resume all work and a single paused run. Pausing or cancelling one run takes one tap, cancellation asks for confirmation, and completed evidence survives. Every command is audited with its channel and update ID, and the daily digest lists all bot actions. Remind about an unanswered decision after one hour, after four hours and then daily. Hold low-priority messages during quiet hours, except production incidents, and use the owner's portal locale.

### AC-05 — Apply process-control actions with single-use tokens

Each button carries an opaque token for a server-side action with an expiry and the expected state revision. Retrying a blocked step, pausing, resuming and cancelling are applied through the core run-control functions and are recorded by a bot action row, an audit event and a history entry, not by a signal (owner ruling, ARCH-34). A run paused by the owner is a run blocked with reason `paused_by_owner`: the core has no separate pause state. The first valid decision from any channel wins, and the other channel shows who decided, where and when. An expired, used or stale token changes nothing and replies with the current state. Configuration, secrets, members and policies remain portal-only. Decisions on waiting human steps, clarification replies, `/new`, starting a task, quota failover and budget changes are also portal-only in release 1 (ARCH-42, ARCH-43). Text from Telegram carries its channel in provenance, and the approval page shows when a run was steered from Telegram.

### AC-06 — Link production and rollback decisions to the portal

A pending production or rollback decision sends a message with the target, short image digest, source SHA and evidence verdict, and one button that opens the exact approval page in the phone's browser. Only an authenticated portal session records the approval (ARCH-25a). No bot command, callback or reply can approve, deploy or roll back, and a crafted callback for such an action is rejected and audited. The approval page, its route and the approval record belong to constant-learning-poc/T5, so this card runs after it.

Scope note (2026-12-26): no rollback approval page or rollback candidate exists yet. owner-channel/T6 delivers the production message; the rollback message's facts and approval-page link are delivered by constant-learning-poc/T9.

### AC-07 — Steer a browser-closed run only from Telegram

Start a synthetic task, close the browser and drive it with the fake Bot API only through a quota park, a retry of a blocked step, and a pause and resume. The run reaches its waiting production approval step. AC-06 covers the message link. Record the decision timeline and confirm that no production action was possible from the bot.

### AC-08 — Enable the owner bot in production

With owner authorization, create a dedicated bot that is separate from the alert bot of `telegram-olympus`, disable group joining, store its token and the owner-channel key in Infisical and enable the `olympus-telegram` workload. Bind the owner through the portal. Verify a delivered notification, a read command, a pause and resume and a portal link, and that another account gets no reply. Confirm that the bot has no webhook and that no second poller runs. Record how to disable the bot without affecting Olympus.

## 6. Verification

Use the [test plan](test-plan.md) and [tracker](tasks/tracker.md).
