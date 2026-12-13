# Running SDD on Olympus

Read [roadmap](roadmap.md) for priorities, [implementation sequence](implementation-plan.md) for cross-feature dependencies, and a feature's manifest for task sequencing. Preserve decisions and evidence on disk so Codex and Claude Code can take over without inheriting a planning conversation.

## Choose a route for the work

- **Quick** for a bounded change with existing contracts and small consequences. Check applicable SDD gates before choosing it.
- **Standard** for a normal feature with clear ownership and a focused integration boundary.
- **Full** for the prepared Olympus pilot packages. Their release authority, runtime isolation, persistence and cross-repository interfaces warrant an independent review of contracts before coding.

Use [architecture map](architecture-map.md) to find existing seams and [design system](design-system.md) to reuse UI conventions. Confirm that file references still match the checked-out revision. Default to existing UI primitives. A new component needs a concrete reason and its own states and checks.

## One task at a time

1. **Plan.** Read the task card, its repository route, exact acceptance criteria and applicable upstream contracts in a clean context. Stop if the target or write scope cannot be established. Name the decisions and evidence that must survive a handoff.
2. **RED.** A separate test author writes the relevant acceptance test and captures the failing command and expected reason. Save an immutable test snapshot or equivalent protected reference. For higher-risk invariants, a small targeted mutation can check that this test detects the intended failure.
3. **GREEN and refactor.** Another agent receives the card and the failing test evidence. Its write scope excludes acceptance tests owned by the test author. If a test needs correction, return the concern to that author. Keep the patch atomic and run the applicable build and tests.
4. **Review.** Start a fresh review context with the diff, relevant spec section, contracts, tests and observed outputs. Prefer the other client when its capabilities fit. Check the same evidence standard in either tool. Record findings with exact citations and re-run the affected checks after corrections.
5. **Handoff.** Work on the card's own branch, in a linked worktree when tasks run in parallel. Produce one reviewable commit per completed task, unless the agreed stage explicitly batches compile-coupled changes. Record the task ID, commit, test output and any skipped check. Merge through a pull request and delete the branch and worktree right after the merge ([branch rule](implementation-plan.md#branches)). Clear the execution context when moving to unrelated work.
6. **Ship.** Run approved acceptance against the deployed version. Verify the digest and rollback decision before changing production. Observe it for the configured window. Close the task only when there is durable evidence for its exit criteria.

Use [task routing](task-routing.md) for model selection and [the portable evidence packet](task-execution-contract.md) for outputs. A live write requires the authorization and identity described by the task, even if a fixture passed.

## Video evidence

An independent agent reviewed the time-aligned YouTube transcript. The practical rules above draw on the author's explanations of [routing by task size](https://www.youtube.com/watch?v=TX4VVabF6Jw&t=136s), [independent review](https://www.youtube.com/watch?v=TX4VVabF6Jw&t=503s), [atomic task cards](https://www.youtube.com/watch?v=TX4VVabF6Jw&t=1034s), [RED/GREEN separation](https://www.youtube.com/watch?v=TX4VVabF6Jw&t=1189s), and [post-release observation](https://www.youtube.com/watch?v=TX4VVabF6Jw&t=1457s). Use the installed SDD version for exact file and gate requirements. Observation duration is an Olympus policy and must be validated for each environment.
