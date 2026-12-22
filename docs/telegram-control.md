---
status: Accepted
authority: ARCH-25, ARCH-25a
updated_at: "2026-12-13"
---

# Telegram control channel

The owner can follow and steer Olympus from a phone. The portal inbox remains the complete record, and the bot is a second view of it with a limited set of actions. Olympus never depends on Telegram to make progress or to keep evidence.

## Goals

- Report a pending decision, a blocked run or an incident within a minute.
- Let the owner inspect, answer, approve non-production gates, pause, resume, cancel and start work without opening the portal.
- Ensure that a compromised Telegram account or bot token cannot release to production, change configuration or read code and secrets.

## Threats and mitigations

| Threat | Effect | Mitigation |
|---|---|---|
| Takeover of the owner's Telegram account through SIM swap or a stolen session | Attacker sends commands as the owner | The owner enables the Telegram two-step password. The bot cannot approve production or rollback ([ARCH-25a](#production-decisions)). Configuration changes are portal-only. The portal can revoke the binding. A daily digest lists every bot action. |
| Bot token leak | Attacker reads pending updates or messages the owner as the bot | Use long polling, so a leaked token cannot inject commands into Olympus. Telegram sets the sender on each update. Keep the token in Infisical and revoke it through BotFather. Messages contain no secrets or code. |
| Telegram stores bot chats on its servers without end-to-end encryption | Message content is exposed outside Helios | Send titles, states, identifiers and portal links only. Never send diffs, logs, stack traces, prompts, secrets or customer data. |
| Replay of a stale button | An outdated decision is applied | Each button holds an opaque single-use token for a server-side action with an expiry and the expected state revision. A changed state answers "already decided" or "changed since". |
| Hostile agent output in a message | Spoofed links or formatting | Send agent-produced text as plain text without a parse mode, and truncate it. Only Olympus generates links and buttons. |
| Message from another user or a group | Unauthorized control | Accept only the bound user ID in its private chat and ignore everything else without replying. Disable group joining in BotFather. |
| Telegram outage | No notifications | The portal inbox is unaffected. The outbox retries delivery and the portal shows the channel as degraded. |

## Architecture

A small `olympus-telegram` process in the Rust workspace runs as a single replica that is replaced with strategy `Recreate`, because two `getUpdates` consumers conflict. Telegram reports a second consumer with HTTP 409.

- **Inbound.** Long polling with `getUpdates` needs no public hostname, webhook secret or Cloudflare route. Confirm an update only after its command is committed, and skip any update ID already recorded.
- **Outbound.** The process drains notification rows from the outbox and records the Telegram message ID, so later state changes edit the same message.
- **Authority.** The process holds no business logic or database write access. It calls the Olympus API with its own machine identity, scoped to the owner channel, and passes the verified Telegram user ID. The API resolves the binding to the member and applies the same authorization as for a portal session.
- **Client.** Call the Bot API directly with `reqwest` and `serde`. Only `getUpdates`, `sendMessage`, `editMessageText` and `answerCallbackQuery` are needed. `teloxide` is the accepted alternative if the command surface grows.
- **Network.** Egress reaches only `api.telegram.org` through the allowlisting proxy. Load the token from Infisical.

The bot is separate from the alert bot behind the OpenObserve destination `telegram-olympus`. It must have no webhook, because a webhook blocks `getUpdates`.

## Binding

1. In the portal, under Account → Telegram, the owner creates a single-use code that expires after ten minutes. The portal shows the link `t.me/<bot>?start=<code>`.
2. The bot receives `/start <code>` in a private chat and records the Telegram user ID and chat ID as pending.
3. The portal shows the Telegram name and asks the owner to confirm. The binding becomes active only after that confirmation.
4. The owner can revoke the binding with `/unlink` or from the portal. Only the owner role can bind in v1. Observer notifications are a later option.

## Action tiers

| Tier | Examples | In the bot |
|---|---|---|
| Read | `/inbox`, `/status <task>`, `/runs`, `/quota`, `/usage` | Immediate |
| Risk-reducing | `/pause` for all work (the cap at zero), pause or cancel one run | One tap; cancel asks for confirmation. These are deliberately the easiest actions. |
| Process control | Answer a clarification, accept a brief, rework or scope change, choose quota failover, retry a blocked step, resume, start a drafted task, `/new <text>` for a draft | Button with a single-use token, or a reply to a question. A budget increase is allowed only up to the policy maximum. |
| Production | Approve a candidate, approve a rollback | A link to the exact approval page in the portal ([ARCH-25a](#production-decisions)) |
| Portal only | Workflows, profiles, integrations, secrets, members, policies, environment bindings and budget policy | The bot replies with a portal link. |

Release 1 offers a part of the process-control tier: retry, resume, accept and reject. The other examples stay in the portal ([ARCH-42](architecture-decisions.md)). What accept and reject decide is open (ARCH-43).

Accepting or rejecting a waiting step becomes a signal in the [signal inbox](features/rust-core/spec.md). Every other action goes through the run-control functions and is recorded as a bot action with an audit event (ARCH-34, ruling 2). The first valid decision from any channel wins. The other channel shows who decided, where and when. Audit records include the channel and Telegram update ID.

## Production decisions

The owner chose option A on 2026-12-13 (ARCH-25a).

| Option | How it works | Assessment |
|---|---|---|
| A · Portal link (accepted) | The message shows the target, the short image digest, the source SHA and the evidence verdict. Its button opens the exact approval page in the phone's browser. The Keycloak and Google session and the API perform the approval. | Keeps one production authority path with Google's second factor. Adds one or two taps when the phone session is active and needs no new authentication code. |
| B · In-bot step-up (possible later upgrade) | Approve in the bot, then enter a TOTP code (RFC 6238) from an authenticator app enrolled in the portal. | Stays in Telegram, and account takeover alone is insufficient. Olympus must own factor enrollment, recovery and attempt limits. A reasonable upgrade if A proves slow. |
| C · One tap in the bot | Approve with a button. | Rejected, because a Telegram account would become production authority. |

A Telegram Mini App does not avoid this choice. Google blocks OAuth sign-in in embedded web views, so a Mini App could rely only on Telegram's own identity, which is option C.

## Messages

- Send one message per decision and edit it as the state changes. After resolution, remove the buttons and show the outcome, actor, channel and time.
- **High priority, sent immediately:** decision needed, run blocked or failed, production incident.
- **Low priority, held during quiet hours:** quota parked, run finished, pull request opened, CI failed. The daily digest adds the usage summary.
- Remind about an unanswered decision after one hour, after four hours and then daily, deduplicated by decision ID.
- Hold low-priority messages during quiet hours. Production incidents bypass quiet hours.
- Use the owner's portal locale, Ukrainian or English.

## Data

| Table | Purpose |
|---|---|
| `telegram_binding` | Member, Telegram user ID, chat ID, state, created, confirmed and revoked times |
| `bot_action` | Opaque token, decision, action, expected state revision, expiry and use time |
| `telegram_message` | Decision, chat ID and message ID, used for edits |
| `telegram_update` | Processed update IDs and the stored polling offset |

Notifications use the shared outbox. Bot actions use the shared request-key and history tables.

## Failure handling

- On HTTP 429, wait for `retry_after`. On 403, when the owner has blocked the bot, mark the channel unavailable in the portal.
- A restart resumes from the stored offset, and recorded update IDs make replays no-ops.
- An expired or used token replies with the current state and a portal link.

## Delivery

The [owner-channel package](features/owner-channel/spec.md) runs between agent delivery and the Constant Learning PoC:

1. Derive the inbox projection and API.
2. Bind and revoke the Telegram identity.
3. Run the polling gateway with outbox delivery.
4. Add read and risk-reducing commands.
5. Add process-control actions with single-use tokens.
6. Link production and rollback decisions to the portal approval page.
7. Prove a browser-closed run steered only from a fake Telegram API.

All cards run against a fake Bot API. Live use needs a bot created by the owner and its token stored in Infisical.

[Decision record](architecture-decisions.md) · [Target architecture](ad.md)
