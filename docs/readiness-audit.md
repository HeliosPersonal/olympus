# Readiness audit

> **Historical record.** The counts and tables below describe 2026-12-16 and are not current. For the present state see the [project status](status.md); for current `ready` flags see the [task inventory](task-inventory.md). On 2026-12-22 [ARCH-42](architecture-decisions.md) reset the unfinished cards of that day to `ready: false` with a "Re-preparation" section. The `olympus.scope` label question listed under "Still open for the owner" was later settled by ARCH-36, ruling 6 (no labeling).

Independent audit of every card against the [Definition of Ready](definition-of-ready.md), most recent round recorded 2026-12-16. Cards were written by one set of agents and audited by fresh fast-tier agents that did not write them, in up to six rounds. A card has `ready: true` only after a passing audit, with exceptions listed below. The [task inventory](task-inventory.md) shows the flags.

58 of 72 cards are ready. The 14 portfolio-expansion cards are planning-only for release 2 and are not dispatchable.

| Package | Ready |
|---|---|
| platform-foundation | 9 / 9 |
| rust-core | 15 / 15 |
| agent-delivery | 11 / 11 |
| owner-channel | 7 / 7 |
| constant-learning-poc | 16 / 16 |
| portfolio-expansion | 0 / 14 |

## Cards not audited after their last edit

- owner-channel/T7: one mechanical fix (Cargo.lock added to the file scope), the auditor's only finding, applied after its audit.
- Edited for ARCH-34 and re-checked against the Definition of Ready by the editing session, not by a fresh fast-tier auditor: agent-delivery/T3, T5, T8, T9 and T11 (T11 is new); owner-channel/T4 and T5; rust-core/T8, T13 and T14; constant-learning-poc/T2, T5, T9 and T15. A fresh audit is still due.
- Cards whose latest audit JSON says not-ready are listed below.

- portfolio-expansion/T1 — Import existing repositories and review immutable target bindings. not audited
- portfolio-expansion/T2 — Add scoped portfolio task and evidence views. not audited
- portfolio-expansion/T3 — Publish immutable workflow revisions from the visual builder. not audited
- portfolio-expansion/T4 — Edit independent branch, target and verification policies. not audited
- portfolio-expansion/T5 — Exercise isolated staging on a second project or synthetic target. not audited
- portfolio-expansion/T6 — Plan and reconcile provisioning of a new project. not audited
- portfolio-expansion/T7 — Configure authenticated integrations and project capabilities. not audited
- portfolio-expansion/T8 — Aggregate redacted telemetry, incident evidence and model usage. not audited
- portfolio-expansion/T9 — Exercise portability checks and the Azure Blob migration path. not audited
- portfolio-expansion/T10 — Validate the full-product exit criteria across two independent routes. not audited
- portfolio-expansion/T11 — Serve the Olympus MCP server and project assistant. not audited
- portfolio-expansion/T12 — Publish role profiles and model settings. not audited
- portfolio-expansion/T13 — Manage account settings, language and sessions. not audited
- portfolio-expansion/T14 — Archive and delete a project. not audited

## Settled by ARCH-34

The owner ruled on these items on 2026-12-16 ([decision record](architecture-decisions.md#accepted-on-2026-12-16)).

- No card owned the GitHub-App-backed `ReleaseDispatcher`: new card agent-delivery/T11, run after constant-learning-poc/T5 and before constant-learning-poc/T15.
- owner-channel/T5 signals: Telegram pause, cancel, resume, failover, retry, start and budget actions are applied through rust-core functions with a `bot_action` row, an audit event and a history entry. Signals exist only for decisions on waiting human steps. Per-run pause is a run blocked with reason `paused_by_owner`; rust-core has no separate pause state.
- agent-delivery AC-09: the allocated subscription share is a 30-day time allocation of the monthly fee, and an attempt with no provider account is recorded with billing mode `api_key`.
- rust-core/T8 and T14: a swept (expired) artifact downloads as `410 artifact_gone`; artifact rows stay append-only.
- owner-channel/T4: the daily digest reads usage through the core-level `olympus_core::usage::run_usd_micros` (agent-delivery/T9).
- Budget policy defaults: 4 hours of wall time and 5 attempts per step, owned by owner-channel and adopted by agent-delivery.
- rust-core/T13: `protected-paths.json` covers `images/`, Dockerfiles, `k8s/`, `helm/`, `terraform/`, compose files and the other paths the agent-delivery/T5 classifier flags, with a shared fixture. This also settles the protected `images/agent/Dockerfile` and its `images.json` entry (agent-delivery/T3).
- constant-learning-poc/T2: `candidate-build.yml` takes an `olympus_operation_key` input and names its run `olympus <key>`, so agent-delivery CI reconciliation (T5, T6) can correlate it.

## Still open for the owner

- `olympus.scope` telemetry label and the partial retirement in platform-foundation/T9: whether to add the label to the Constant Learning and Overflow applications.
- Agent node size: set from measured subscription concurrency (ARCH-29).
- Kubelet `podPidsLimit` (live node work) and the quota pod count default of 10: pending node sizing.
- First release: its previous digest was never observed healthy, so the owner records it as known-good before any rollback proposal (constant-learning-poc/T9).
- Owner steps listed in the constant-learning-poc/T12 card: the release kubeconfig secret `CL_RELEASE_KUBECONFIG`, and the Infisical-to-cluster Secret keys (`OLYMPUS_GITHUB_PINS`, `OLYMPUS_OPENOBSERVE_AUTH`, `OLYMPUS_TELEGRAM_BOT_TOKEN`, `OLYMPUS_OWNER_CHANNEL_CREDENTIAL`, `OLYMPUS_GITHUB_APP_ID`, and the App values plus `OLYMPUS_RELEASE_DISPATCH=github` that agent-delivery/T11 needs). There is no operator in Helios, so the owner creates the Secrets by hand.

## Recorded notes without a ruling

These came from card completion. They need no decision now.

- owner-channel/T1, T2, T4, T5 and T6 include portal UI that the spec and test plan do not list. owner-channel/T3 is oversized (5 Steps); split it if an audit objects.
- constant-learning-poc: T11 renders everything disabled (`olympus_enabled=false`), so T12 includes a reviewed pull request that enables it (`terraform/olympus.auto.tfvars.json` with digests). T8 provides the API only; T15 mentions a portal observation panel that no card builds, and T8 assumes kube-state-metrics and error-ratio streams exist in OpenObserve. Portal static hosting by olympus-api is undefined in rust-core/T13, and the ValidatingAdmissionPolicy needs K3s 1.30 or newer. T7 deletes `deploy.py` (rust-core T13 R1 allows it) and owns the `docs/deployment.md` text. constant-learning-poc/T14 was marked ready after one added check (`workflow_last_run_guard_failed`) and not re-audited.
- agent-delivery: the agent Job node is separate, so branches move as git bundles and the Job-side credential-refresh route stores refreshed credentials AES-256-GCM encrypted. T8 publishes revision 2 of workflow `default` (13 nodes); `olympus-admin publish-agent-workflow` runs after `register-project`, and the owner is asked before publishing to a live project. A token overshoot inside one attempt cannot be stopped mid-flight and is recorded afterwards. Client CLI event shapes are written from memory of the documented interfaces, and live calibration is separately gated. T8 `ci` uses the fixed workflow `candidate-build.yml` (Constant Learning only); other projects need configuration later. Target repository per project lives in T8's `project_repository` table, so the owner runbook runs `olympus-admin set-repository --slug constant-learning --repo <owner>/constant-learning` after `register-project` and `publish-agent-workflow`, and T10's seed calls `set_project_repository`.
- owner-channel/T7 was marked ready after a one-line mechanical fix (Cargo.lock added to `files_hint`), not re-audited.

## rust-architecture and ci-pipeline (2026-12-20)

Four rounds of fresh fast-tier audits (`haiku`) against the [Definition of Ready](definition-of-ready.md) covered the six guardrail cards of rust-architecture (T1 to T6) and the six cards of ci-pipeline. Each round's findings were applied before the next.

| Card | Result of the last audit |
|---|---|
| rust-architecture/T1, T6 | ready |
| ci-pipeline/T1, T3, T5, T6 | ready |
| rust-architecture/T2, T3, T4, T5 | not ready after round 4; the round 4 findings were applied afterwards and not re-audited |
| ci-pipeline/T2, T4 | not ready after round 4; the round 4 findings were applied afterwards and not re-audited |
| rust-architecture/T7 to T21 (superseded for the open cards by ARCH-41) | not audited; `ready: false` on purpose, because the code moves between cards. The dispatching session completes each against the code at that moment and a fresh fast-tier agent audits it |

The cards that are not ready stay `ready: false`, so `node tools/sdd/task-route.js next` reports `prepare: true` and the session re-audits before starting.

## rust-architecture after ARCH-41 (2026-12-22)

Three rounds of fresh fast-tier audits (`haiku`) covered the eight open cards. T10, T11, T16 and T17 passed. T12, T15, T18 and T21 were marked ready after the wording fixes from the third round (type origin, acceptance scope, test mapping, step order), which were not re-audited. A rehearsal of T10 and T11 in a throwaway copy, without the failpoint change, passed the architecture check.
