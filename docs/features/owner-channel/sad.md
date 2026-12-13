# Architecture slice — Owner decision inbox and Telegram control

## Scope

Show the owner every pending decision in one portal inbox and let the owner follow and steer runs from a Telegram bot, while production and rollback approval stay in the portal.

[Target architecture](../../ad.md), [owner decisions](../../architecture-decisions.md) and the [Telegram control design](../../telegram-control.md) govern identity, command scope and message content. This dossier records task boundaries and the proposed verification.

## Runtime boundaries

- **T1 Derive the decision inbox from waiting steps.** Project each waiting `human` step, blocked run, parked quota and pending production decision into one inbox item with kind, project, task, run, reason, deadline and permitted actions. Items derive from execution state, so resolving the step removes its item in the same transaction. Observers see a redacted read-only inbox. The portal lists, filters and deep-links items.
- **T2 Bind and revoke the owner's Telegram identity.** The portal issues a single-use code that expires after ten minutes. `/start <code>` in a private chat records the Telegram user and chat IDs as pending, and the binding becomes active only after the owner confirms it in the portal. Only the owner role can bind. Revocation from the portal or `/unlink` applies from the next update. Updates from any other user, chat or group get no reply and change no state.
- **T3 Run the polling gateway with a leader lock and outbox delivery.** A single `olympus-telegram` process long-polls the Bot API under a PostgreSQL advisory lock, and a second copy stays idle. It stores the offset after each command commits and treats a repeated update ID as a no-op. It drains notification rows from the shared outbox, records message IDs and edits each message as its decision changes. It waits for `retry_after` on HTTP 429 and marks the channel unavailable on HTTP 403. It calls the Olympus API with its own owner-channel identity and has no database write access. Messages contain titles, states, identifiers and portal links only. Agent text is plain, truncated and sent without a parse mode.
- **T4 Answer read and risk-reducing commands.** `/inbox`, `/status <task>`, `/runs`, `/quota` and `/usage` return scoped summaries. `/pause` sets the shared Job cap to zero and `/resume` restores it. Pausing or cancelling one run takes one tap, cancellation asks for confirmation, and completed evidence survives. Every command is audited with its channel and update ID, and the daily digest lists all bot actions.
- **T5 Apply process-control actions with single-use tokens.** Each button carries an opaque token for a server-side action with an expiry and the expected state revision. Accepting a brief, rework or scope change, choosing quota failover, retrying a blocked step, resuming, starting a drafted task, answering a clarification by reply and raising a budget up to the policy maximum each become one signal in the signal inbox. The first valid decision from any channel wins, and the other channel shows who decided, where and when. An expired, used or stale token changes nothing and replies with the current state. Configuration, secrets, members and policies remain portal-only.
- **T6 Link production and rollback decisions to the portal.** A pending production or rollback decision sends a message with the target, short image digest, source SHA and evidence verdict, and one button that opens the exact approval page in the phone's browser. Only an authenticated portal session records the approval (ARCH-25a). No bot command, callback or reply can approve, deploy or roll back, and a crafted callback for such an action is rejected and audited.
- **T7 Steer a browser-closed run only from Telegram.** Start a synthetic task, close the browser and drive it with the fake Bot API only through a clarification, a rework decision, a quota park, and a pause and resume. The run reaches the production approval request, whose message links to the portal. Record the decision timeline and confirm that no production action was possible from the bot.

## Recovery

The portal inbox is the record and works without Telegram. Bot actions are signals with request keys, so replays are no-ops. A restart resumes polling from the stored offset. Only an authenticated portal session can approve production or rollback.

[Test plan](test-plan.md) · [Task graph](tasks/_epic.md)
