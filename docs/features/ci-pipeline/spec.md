---
status: Draft
authority: ARCH-40
---

# Specification — CI pipeline structure and conventions

## 1. Context

All CI lives in one `.github/workflows/ci.yml` with four jobs named by id (`rust`, `supply-chain`, `portal`, `workflows`). The jobs have no readable names or timeouts, many steps are unnamed, `rust` runs format, lint, build and test in one serial job, tool versions of the security checks float, the advisory ignores are written twice, nothing caches Node or Playwright, `tools/sdd/task-route.test.js` is never run, and a failed run gives little to read. This package restructures CI along common practice and makes its conventions checkable, so agents that edit workflows stay inside them. [Rust architecture rules](../../rust-architecture.md) · [Decision ARCH-40](../../architecture-decisions.md)

## 2. Scope

CI workflows, their conventions check, Dependabot, CODEOWNERS and the pull-request template. No deployment pipeline and no change to what the tests check. The package interleaves with [rust-architecture](../rust-architecture/spec.md): it needs that package's `cargo xtask arch` baseline engine (T2 to T4) and agent instructions (T6), and rust-architecture T7 waits for this package's last card.

## 3. Boundaries

Workflow files, `.github/` and the protected paths are merged by the owner. A workflow change is proven only by a run on its pull request. No secrets are added. Repository settings (branch protection, required reviews) are owner decisions and are not changed here.

## 4. User stories

### US-01

As the Olympus owner, I want the CI pipeline to be readable, fast, secure and checked against written conventions so that every agent that edits it stays inside the same rules and a failed run tells me what to fix.

## 5. Acceptance criteria

### AC-01 — Workflow conventions are executable

`cargo xtask arch` checks every workflow for a workflow name, readable job and step names, a timeout of at most 60 minutes per job, least-privilege permissions, actions pinned by commit SHA with a version comment, cancel-in-progress concurrency on pull-request workflows and credential-free checkouts. Each rule is proven by a failing and a passing fixture, and existing violations are recorded in the shrink-only baseline.

### AC-02 — CI is split into focused, named workflows

The single `ci.yml` is replaced by `rust.yml`, `portal.yml`, `supply-chain.yml` and `workflows.yml`. Every workflow, job and step has a human-readable name, every job has a timeout, pull-request runs cancel superseded runs, and every check that ran before still runs.

### AC-03 — CI output says what happened

Each run summary shows per-target test counts and fails when a test was silently ignored; a formatting failure says how to fix it; a failed run uploads the test log or the Playwright report for seven days.

### AC-04 — Supply-chain and workflow security are hardened

`cargo-deny` and `cargo-audit` are pinned, the advisory ignores exist once per tool and the two lists are tested for equality, a weekly scheduled audit runs, `zizmor` and `actionlint` check the workflows, and Dependabot groups updates with a Conventional Commits prefix.

### AC-05 — CI is faster where it can be

Pull requests run only the workflows their files affect while `main` always runs everything; Rust, npm and Playwright caches are scoped, and the run times before and after are recorded.

### AC-06 — The pipeline enforces the Rust rules and is documented

CI runs `cargo xtask arch --against origin/main` and the SDD node tests. `docs/ci.md` documents every workflow, `.github/CODEOWNERS` names the owner of the protected paths and `.github/pull_request_template.md` carries the evidence fields.

## 6. Non-functional requirements

- No check that ran before is dropped; the coverage map in card T2 proves it.
- Every new action is pinned by commit SHA.
- Each card is one pull request, merged by the owner.

## 7. Open questions

Making `CODEOWNERS` mandatory needs branch protection, which ARCH-36 declined. Recorded in card T6 as an owner decision.
