---
status: Draft
authority: ARCH-01–42
---

# Specification — Constant Learning production-only proof

## 1. Context

Prove the first Olympus release end to end using the existing React UI, new Rust core and a disposable exact-image check. Constant Learning has one live target, production, with separate owner approval for promotion and rollback.

## 2. Scope

Execute this package through the [active queue](../../implementation-plan.md). The [owner decisions](../../architecture-decisions.md) define the baseline. Earlier dossiers are reference material.

## 3. Boundaries

Live work needs scoped authorization. Retain secret-free evidence. Keep deployment and rollback approval candidate-specific.

## 4. User stories

### US-01

As the Olympus owner, I want to prove the first Olympus release end to end using the existing React UI, new Rust core and a disposable exact-image check. Constant Learning has one live target, production, with separate owner approval for promotion and rollback so that I can verify the next phase against concrete evidence.

## 5. Acceptance criteria

### AC-01 — Inventory Constant Learning production bindings and alternate release paths

Pin repository and approved build ref, the deployed digest, workload and ingress identities, the resource ownership map, protected GitHub paths, telemetry links, and rollback compatibility. Identify every direct or legacy production entry point and record which claims still require scoped authority evidence. Do not query secret values or change providers.

### AC-02 — Separate candidate build from production on Constant Learning CI

Add a candidate build path for the approved source revision with a pinned digest and producer/run identifiers. A branch push, an untrusted ref or candidate job has no production credential and cannot enqueue a production deployment. Keep fixture work isolated from existing live release settings. Name each build run after the Olympus operation key it was dispatched with, so Olympus can find the run again after a lost response (owner ruling, ARCH-34). The build accepts the main branch, or an `olympus/*` role branch whose head is the input SHA so that Olympus CI can run on agent branches, and no other ref. Source code of the candidate runs only in jobs without an OIDC token or a package write permission. A separate job that runs no candidate source posts the evidence (ARCH-42).

### AC-03 — Smoke-test the exact built image in a disposable fixture

Run the exact built digest with isolated test data and credentials. Check startup and a representative application health response, then remove the fixture. The build remains ineligible when the test times out, a different digest runs, evidence is incomplete, or a production service would be reached. This does not create an app staging target.

### AC-04 — Attach authenticated CI and QA evidence to the release candidate

A trusted, scoped producer records the exact QA-tested source, candidate digest, test run, disposable smoke result and target revision. Untrusted, replayed, partial, mismatched and stale events cannot substitute or qualify proof. Expose a redacted projection through the Rust API. Producers authenticate with GitHub Actions OIDC tokens pinned to repository, ref, workflow and environment (ARCH-30). Simulated or estimated evidence never qualifies a candidate. Evidence comes only from the build of the merged commit on `main`, and agent-delivery/T12 records the pair evidence (ARCH-42).

### AC-05 — Require an explicit approval bound to the exact production candidate

The owner can approve one current production candidate for a pinned target, source SHA, image digest and verification revision. Persist immutable approval and consumable operation identity atomically. Observer, expired, changed, revoked or cross-project decisions cannot dispatch a release. The portal clearly distinguishes Ready for approval from deployed. The decision inbox and Telegram message link to this page, and the bot cannot record the approval (ARCH-25a). Approval and rollback require authentication within the last ten minutes and a POST with Origin and CSRF checks.

### AC-06 — Render a protected Helios deploy route for the approved digest

The protected route validates approval and target revision, deploys just the approved digest without rebuilding, and records the observed generation. Reconcile already-accepted operations before retry. The release identity has no authority over neighboring workloads and the proposed change leaves current namespace, ingress, data and secret bindings intact where that scope is verifiable. The release Role includes `list` on the one Deployment, which `kubectl rollout status` needs.

### AC-07 — Rehearse the legacy Constant Learning bypass shutdown

Prepare the controlled transition that turns former main pushes into builds or approval requests. Keep the approved protected workflow as the only production deploy path. Prove push, manual dispatch, retry and stale instructions cannot invoke an old privileged action. Define how to halt rollout without re-enabling an unapproved production path.

### AC-08 — Correlate post-release telemetry with the deployed generation

Start a bounded observation automatically after an approved rollout. Correlate fresh authoritative signals with the exact deployed generation, attach confirmed findings and create at most one linked incident task under policy. An empty, stale or mismatched window stays unknown and cannot pass.

### AC-09 — Prepare owner-approved rollback and prove repeat-safe dispatch

For a correlated regression prepare a separate rollback proposal to a proven previous digest and target, with evidence of compatible data migrations. Missing compatibility, unknown cause or unknown last good digest blocks execution. Deliver the proposal to the decision inbox and Telegram with a link to the portal approval page. A fresh owner approval in the portal is required and is reconciled on replay.

### AC-10 — Prove the browser-closed production-only lifecycle in a fixture

One synthetic task runs with the browser closed through independent Developer and QA, exact-image smoke, blocked and then valid manual approval, one deployment of the pinned digest, automatic monitoring and a rollback proposal that still requires new approval. No standing staging target and no live writes.

### AC-11 — Render the PoC deployment and private service boundaries

Render separate Rust API and orchestrator workloads, database role and connection budget, artifact PVC, isolated Job policy with the agent priority class, quota and allowlisting egress proxy on the existing node (ARCH-29, amended 2026-12-28), Keycloak client and Cloudflare Access with private internal paths. Bind machine routes to separate identities and prove alternate origin denied before rollout. Include the `olympus-telegram` workload with its identity, Infisical path and Telegram egress, the webhook tunnel hostname, resource requests and limits with a priority class below the applications, database role limits, the backup schedule and the Olympus alert rules. Helios is the only source of these manifests (ARCH-42). A test asserts that every variable, Secret key and database role the binaries read is rendered. The alert rules live in the `openobserve-config` module and cover the metrics and thresholds of rust-core/T14.

### AC-12 — Enable the authorized production PoC control plane

With separately authorized platform scope (amended 2026-12-28: no agent node is joined), apply reviewed configuration and verify private data routes, deployed Rust processes, Olympus database backup/restore proof, persistent artifacts, allowed Google/Keycloak portal identity and denial of direct-origin and machine routes. Leave Constant Learning unchanged. Install the reviewed guarded Helios workflow and target configuration in a deny-by-default state. Verify it rejects production invocation without an exact approval while leaving the currently deployed image unchanged. Configure the GitHub App ruleset that limits it to `olympus/*` branches, with a bypass for pull requests only, and a second ruleset on `main` that requires the checks and an up-to-date branch and has no bypass for the App (ARCH-42). Load every Secret from Infisical, and register the project, repository, release target and Job cap. Run the first scheduled backup and a restore drill from it, and confirm that Olympus alerts reach the owner without Olympus.

First-install evidence must show that a real backup of the empty Olympus schema can be restored and accepted by the ordinary migration gate. Produce that disposable proof before live enablement (ARCH-48).

### AC-13 — Authorize and apply closure of the legacy production paths

With specific owner authorization, apply the reviewed trigger and credential transition. Before any new live promotion, prove a main push and former launch routes cannot write to production without approval. Stop and record a blocker if any route still permits an unauthorised write. Automatic merge stays disabled until this closure is proven (ARCH-42).

### AC-14 — Verify live production isolation and protected delivery readiness

Under explicit non-deploy authorization, verify installed protected workflow and exercised legacy denial, exact target identity, scoped release permissions and denial on neighboring resources. If scope cannot be safely enforced, block on dedicated namespace migration. Capture a verified rollback candidate and compatibility evidence. Rehearse the break-glass rollback that works while Olympus is down, write the node rebuild runbook for the single K3s server, and record the rollback and restore timings (amended 2026-12-28).

Prepare and test the admission policy in a Helios fixture before its separately approved installation. Verify the installed revision and the workload scope before issuing GO (ARCH-49).

### AC-15 — Deploy the separately approved Constant Learning digest

Require the previous live readiness proof, exact verified image and explicit production approval. Dispatch once for the pinned target and digest; verify the workload reports that digest. Deny missing or superseded approval. Stop on mismatch. Monitor automatically. This grant does not authorize rollback.

### AC-16 — Close the production-only proof with audit and monitoring evidence

Record links from one owner-initiated run to the independent implementation and QA commits, exact image smoke, explicit production approval, rollout digest and complete post-deploy observation. Include synthetic restart and rollback evidence, live or skipped gates and absence of unauthorized operations. Confirm this release did not depend on a standing staging target.

### AC-17 — Seed the live runtime and run the first live agent task

With owner authorization, publish the role profiles, egress allowlist and delivery workflow, register the subscription account and prove one Job that calls Claude Code through the proxy. Then run one small, owner-chosen Constant Learning task with real Developer and QA agents to a candidate that waits for approval. The owner merges the pull request of the first run, and automatic merge is enabled for the project only after it. Record the commits, usage, duration and cost labels. Stop on an unexpected network path, a credential in an artifact or a merge that skips a condition. This card deploys nothing.

The first live run uses a README-only change and the owner-approved bounds in ARCH-50. The owner merges the verified integration PR before the candidate is published from main.

## 6. Verification

Use the [test plan](test-plan.md) and [tracker](tasks/tracker.md).
