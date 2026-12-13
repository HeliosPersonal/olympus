# Architecture slice — Independent agent execution and candidate verification

## Scope

Run role-separated developer and QA work behind a common scoped task contract, then connect exact, independently verified evidence to the release pipeline.

[Target architecture](../../ad.md) and [owner decisions](../../architecture-decisions.md) govern storage, identity, access and deployment. This dossier records task boundaries and the proposed verification. Record the detailed implementation contract in its owning design or implementation card.

## Runtime boundaries

- **T1 Accept an immutable analyst brief before role work starts.** Persist an analyst artifact with acceptance criteria, cases, declared interfaces and a distinct revision. Reject unclear or incomplete evidence. Every Developer and QA attempt pins the same accepted revision. A requirement change requires a new recorded revision and invalidates any paired test verdict based on superseded criteria.
- **T2 Pin separate worktrees and role-owned revisions.** Create separate local fixture worktrees for Developer and QA from pinned references without using a user checkout. QA can read declared interfaces and create acceptance checks in its own scope. Developer cannot amend QA checks. A fallback or conflict does not silently change a pinned source or branch owner.
- **T3 Validate one scoped task packet and result contract across both clients.** Codex and Claude Code adapters consume one versioned task envelope with role, immutable revision, permitted tools, budget and deadline. Validate normalized outputs, stable artifact references, findings and explicit missing usage. Invalid evidence and unsupported client features yield a visible configuration or execution failure. No third-party runtime, arbitrary shell or unapproved metering gateway is needed.
- **T4 Render an isolated Kubernetes agent Job from a scoped grant.** A role attempt yields a Job in an allowed execution namespace with an isolated workspace, scoped identity, wall-time and resource limits, approved egress and no broad platform credentials. A missing grant or cross-project request must be denied before a Job is created. Store an operation key and reconcile an existing Job before any retried submission.
- **T5 Authorize named Git, PR and CI tools per role and project.** Typed operations validate caller, workspace, project, run, role, repository, environment, operation and immutable version. A human browser session or unscoped agent request cannot authenticate a machine command. Reject expired, revoked or cross-project grants and log a redacted audit event. A successful tool acknowledgment never counts as deployment or independent QA proof.
- **T6 Reconcile scoped branch, PR and CI operations after a lost response.** Reserve a stable key and expected resource revision before each permitted external write. A timeout after provider acceptance resolves to the same branch, PR or CI execution after restart. A changed payload, wrong target or unverifiable response becomes a blocked finding. Do not retry an uncertain external mutation without reading authoritative state.
- **T7 Verify the exact Developer and QA commit pair.** Compose the two exact immutable commits in a temporary verification ref and preserve the original role ownership of acceptance checks. The verdict binds task, run, analyst criteria revision, Developer SHA, QA SHA and verified candidate tree. Changes to either SHA, criteria or candidate tree invalidate the verdict. Missing contributions and merge conflicts are visible findings.
- **T8 Return failed verification to the responsible role with retained evidence.** Track implementation, QA, environment or requirement failures using the same scoped task and stable attempt history. Route test corrections only to QA with recorded review; route implementation defects only to Developer. Resume from the last verified checkpoint within the pinned budget. An ambiguous classification or exhausted limit remains blocked; out-of-scope work is linked and not silently folded into the run.
- **T9 Expose attributable agent usage and budget outcomes.** Record scoped model and attempt, provider usage when available, explicit estimates or unknowns, elapsed time and exhaustion reasons. Duplicate events do not increase cost. Use portable CLI evidence without assuming an unapproved gateway or billing path.
- **T10 Exercise a browser-closed task through independent agent verification.** Start a synthetic task from the existing UI, close the browser, and prove that the two role-owned branches, a pinned evidence pair and artifact references are retained across restart. Force rework once and verify it is visible under the same run without rerunning a completed independent branch unnecessarily. No production mutation is authorized by this fixture.

## Recovery

Reconcile external outcomes by stable identity before retry. Sleep, manual approval and blocked states retain their recorded reason. Old results cannot authorize newer revisions. Only an authorized card can change a live target.

[Test plan](test-plan.md) · [Task graph](tasks/_epic.md)
