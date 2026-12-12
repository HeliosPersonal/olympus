---
status: Draft
owner: "Olympus delivery lead"
reviewers: ["Implementation reviewer", "Release reviewer"]
updated_at: "2026-12-12"
feature_size: "L"
---

# Spec — helios-delivery

## 1. Context

Use one desired record per project and environment in Helios. Build and test in the application repo. The Helios workflow reads the desired commit and applies only the pinned digest to the authorized namespace. Azure-backed Terraform stays in the infrastructure boundary.

Roadmap step 1–2. [Idea brief](../../idea-brief.md) · [Roadmap](../../roadmap.md).

- [Constant Learning CI](../../../../constant-learning/.github/workflows/ci-cd.yml#L71)
- [Existing staging overlay and production bootstrap](../../../../constant-learning/docs/deployment.md#L56)
- [Shared namespaces](../../../../infrastructure-helios/terraform/namespaces.tf#L8)
- [Azure backend](../../../../infrastructure-helios/terraform/provider.tf#L4)
- [Baseline assignments](../../agent-tasks.md)

## 2. Goals

Prove access independently and deploy one candidate built by the isolated Constant Learning staging producer to an isolated staging namespace from Helios desired state, with rollout and HTTP readiness evidence.

## 3. Non-goals

Production migration, centralized secret-value access and GitOps-controller adoption are outside this slice. The staging-evidence feature owns the synthetic learner business journey. Olympus backlog execution consumes the resulting evidence in a later slice.

## 4. User stories

### US-01: Helios delivery foundation and Constant Learning staging

**As a** the portfolio owner
**I want** an isolated Constant Learning staging rollout owned by Helios
**So that** I can verify the exact candidate before considering production

## 5. Acceptance criteria

### AC-01 (US-01) — Collect a redacted staging readiness report

**Given** the tracked configuration and authorized metadata access
**When** an operator checks readiness
**Then** the report separates verified repository, runner and cluster, Infisical and personal Azure access, marks unavailable evidence, and requests no secret values or live changes

### AC-02 (US-01) — Validate the Helios target record

**Given** a candidate staging target record
**When** validation runs
**Then** the target identifies an immutable candidate and separate staging bindings, and production bindings or mutable tags are rejected

### AC-03 (US-01) — Plan the dedicated staging namespace

**Given** an accepted staging target record and a Terraform plan for the dedicated namespace
**When** plan validation runs
**Then** the namespace is separate and any unexpected shared resource replacement is blocked before apply

### AC-04 (US-01) — Publish immutable CI candidate outputs

**Given** an approved non-main Constant Learning source SHA and a staging-only producer identity
**When** the explicitly dispatched staging producer builds, tests and publishes the candidate
**Then** CI records the verified source SHA, image digest and producing workflow run ID; a main or unknown ref is rejected and no production job is queued

### AC-05 (US-01) — Apply the digest-pinned staging candidate

**Given** a successful CI source revision and build digest
**When** the staging workflow receives the candidate
**Then** it verifies the source SHA and digest against the producing workflow, renders matching manifests and serializes rollout for that project and target

### AC-06 (US-01) — Record requested and observed rollout evidence

**Given** a staging deployment attempt and an observable fixture endpoint
**When** rollout completes, times out or fails
**Then** CI records the requested and observed digest, rollout result and run reference, and never reports a failed or mismatched attempt as verified

### AC-07 (US-01) — Check staged Constant Learning HTTP readiness

**Given** an isolated Constant Learning fixture endpoint and a matching verified rollout
**When** the HTTP readiness checks succeed, fail or time out
**Then** the readiness result and evidence refer to the same staging digest, and only a healthy endpoint satisfies the deployment readiness gate

### AC-08 (US-01) — Prove the isolated live staging cutover

**Given** a complete readiness report, reviewed Terraform plan and explicit permission to change staging
**When** the Helios Actions workflow applies a staging candidate
**Then** the exact digest becomes available on the isolated endpoint and HTTP readiness passes without using production resources

## 6. Non-functional requirements

- Retries and replays must preserve the identity of the originally approved or requested revision.
- Every run must yield an attributable state and timestamped evidence references or an explicit blocked/inconclusive result.
- A failed integration prerequisite cannot cause fallback to a different target.

### Observable quality gates

- 0 production jobs queued by staging candidate workflow fixtures.
- 0 unrelated namespace or shared resource changes in a validated staging plan.
- Live rollout timeout: delivery owner confirms before the first authorized apply.

## 6.1 Security / privacy

Publish evidence and credential references only. Separate build, metadata and deploy credentials. Prevent production writes before approved controls exist.

## 7. Metrics / KPIs

Record time from start to verified result, outcomes by target, duplicate or stale attempts prevented, and completeness of the desired and observed digest linkage. Establish service-level baselines with the pilot.

## 8. Open questions

Use a dedicated staging namespace and explicit target binding. Its final DNS, bot, database and credential references may be decided after preflight. Existing shared infrastructure remains owned by Helios. Unverified live bindings are implementation gates, with dry fixtures available while they are unresolved.
