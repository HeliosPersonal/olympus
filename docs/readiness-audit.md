# Readiness audit

Independent audit of every card against the [Definition of Ready](definition-of-ready.md), most recent round recorded 2026-12-16. Cards were written by one set of agents and audited by fresh fast-tier agents that did not write them, in up to six rounds. A card has `ready: true` only after a passing audit, with exceptions listed below. The [task inventory](task-inventory.md) shows the flags.

57 of 71 cards are ready. The 14 portfolio-expansion cards are planning-only for release 2 and are not dispatchable.

| Package | Ready |
|---|---|
| platform-foundation | 9 / 9 |
| rust-core | 15 / 15 |
| agent-delivery | 10 / 10 |
| owner-channel | 7 / 7 |
| constant-learning-poc | 16 / 16 |
| portfolio-expansion | 0 / 14 |

## Cards not audited after their last edit

- owner-channel/T7: one mechanical fix (Cargo.lock added to the file scope), the auditor's only finding, applied after its audit.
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

## Open items for the owner

## owner-channel (from card completion)
- T5: rust-core T6 signals exist only for waiting human/wait steps; bot control actions are applied through rust-core functions with a bot_action row + audit/history record instead of signals. Needs owner ruling (spec AC-05 says "each becomes one signal").
- Budget policy maximum undefined anywhere: owner-channel defines table budget_policy (4 h wall clock, 5 attempts); agent-delivery must adopt.
- Per-run pause defined as run blocked with reason paused_by_owner (rust-core has no pause).
- T1, T2, T4, T5, T6 include portal UI not listed in the spec/test plan.
- T3 oversized (5 Steps); split if audit objects.
## constant-learning-poc fixture cards (T1–T11) gaps
- No card owns the GitHub-App-backed ReleaseDispatcher (dispatches olympus-deploy.yml); agent-delivery T5/T6 should own it. T15 cannot run live without it.
- Release kubeconfig secret CL_RELEASE_KUBECONFIG: no card creates it (T12 needs an owner step).
- T11 renders everything disabled (olympus_enabled=false): T12 must include a reviewed PR enabling it (terraform/olympus.auto.tfvars.json with digests).
- Infisical -> cluster Secrets: no operator in Helios; owner creates Secrets by hand. Keys missing from T12: OLYMPUS_GITHUB_PINS, OLYMPUS_OPENOBSERVE_AUTH, OLYMPUS_TELEGRAM_BOT_TOKEN, OLYMPUS_OWNER_CHANNEL_CREDENTIAL, OLYMPUS_GITHUB_APP_ID.
- T8 provides API only; T15 mentions a portal observation panel that no card builds. T8 assumes kube-state-metrics and error-ratio streams exist in OpenObserve.
- T9: first release's previous digest was never observed healthy; owner must record it as known-good before any rollback proposal.
- Portal static hosting by olympus-api undefined in rust-core T13; ValidatingAdmissionPolicy needs K3s >= 1.30.
- T7 deletes deploy.py (T13 R1 allows it); T7 now owns the docs/deployment.md text.
## rust-core T14
- Download status of a swept (expired) artifact is undefined: T8 makes the artifact table append-only so rows cannot be deleted. Keep as is, or have T8 add a 404/410 case for swept artifacts.
## agent-delivery (from card completion)
- Agent Job node is separate: branches move as git bundles; Job-side credential-refresh route stores refreshed credentials AES-256-GCM encrypted.
- T8 publishes revision 2 of workflow `default` (13 nodes: gate_tests reworks qa, ci_gate reworks developer); `olympus-admin publish-agent-workflow` must run after register-project. Ask owner before publishing to a live project.
- AC-09 "allocated subscription share" formula: 30-day time allocation of the monthly fee (needs owner confirmation). Token overshoot inside one attempt cannot be stopped mid-flight (recorded after).
- AC-06 CI reconciliation needs the target repo's CI workflow to declare an olympus_operation_key input and run-name (Constant Learning CI change nobody owns).
- images/agent/Dockerfile and its images.json entry are protected paths; protected-paths.json does not yet cover images/.
- Pod process limit needs kubelet podPidsLimit (live node work); quota pod count default 10 pending node sizing.
- Client CLI event shapes written from memory of documented interfaces; live calibration separately gated.
- agent-delivery T9: attempts with no provider account are recorded with billing_mode 'api_key' (card author's choice); confirm.
- agent-delivery T8: the ci tool operation uses the fixed workflow `candidate-build.yml` (Constant Learning only); other projects need configuration later.
- constant-learning-poc T2 candidate-build.yml has source_sha input and run-name "candidate <sha>" but no olympus_operation_key input that agent-delivery T5/T6 correlate CI on (the owner-side CI change noted earlier).
- agent-delivery T5 protected-path classifier covers Dockerfile and k8s/helm/terraform/compose paths; rust-core T13 protected-paths.json lacks them — align the json.

## agent-delivery T8
- Target repository per project is stored in T8's `project_repository` table (rust-core `register-project` takes only slug and name). Owner runbook must run `olympus-admin set-repository --slug constant-learning --repo <owner>/constant-learning` after `register-project` and `olympus-admin publish-agent-workflow`, before the first `ci` step. T10's seed must call `set_project_repository` for its fixture project.
- owner-channel T4: the daily digest prints "usage not recorded yet" until agent-delivery provides a usage source the orchestrator can reach (UsageSource lives only in the API AppState). Accept, or require a core-level usage read.
- owner-channel T7 marked ready after a one-line mechanical fix (Cargo.lock added to files_hint, the auditor's only finding); not re-audited.
- OPEN GAP: no card implements the GitHub-App-backed ReleaseDispatcher (real dispatch of olympus-deploy.yml). PoC T5 defines the trait and a fake; agent-delivery T5/T6 own GitHub tools but not this dispatcher. Needed before PoC T15 can run live. Decide: add a card (recommended: owner-channel-independent, in agent-delivery or PoC) before T15.
- constant-learning-poc T14 marked ready after one added check (workflow_last_run_guard_failed), the auditor's only finding; not re-audited.

