# Route an Olympus task to its repository

The [active queue](implementation-queue.json) is the allowlist. It maps each package and card to a repository and execution class. Earlier manifests and trackers are available in Git history.

## Resolve the destination

```sh
node tools/sdd/task-route.js platform-foundation T1
```

The resolver checks the canonical HeliosPersonal origin, returns a pinned local Git revision, source checkout, exact card, write-path hints and verification commands. Fixture-only cards can verify a linked worktree with `--base <full-sha> --checkout <absolute-path>`. Use `--workspace` for alternative sibling locations. The resolver does not create a worktree, launch an agent or grant provider capabilities.

## Keep the worker in the routed checkout

1. Select the next card in the [serial queue](implementation-plan.md#one-task-at-a-time). Verify all prerequisites and follow the relevant execution class. For fixture work, record assignment before giving the exact [task packet](task-execution-contract.md) and verified worktree to an agent.
2. Run the expected build and named relevant tests. Rust tasks list Cargo checks. Portal tasks list npm checks under `portal/`. Run `node --test tools/sdd/task-route.test.js` from the repository root when changing the resolver or active registry. Helios Terraform plans run backend-free in fixtures. Constant Learning checks use its .NET and deployment tooling. Record actual outputs and skipped or blocked checks.
3. Run independent review and record the result in the task card, manifest and tracker. Verify that every changed file stays within the assigned path scope.

| Class | Execution boundary |
|---|---|
| `fixture-only` | Local or isolated fixture implementation. The routed workspace and named tests can be verified. No live provider authority follows from this route. |
| `metadata-only` | Read-only inventory or evidence. No runnable verification commands or execution worktree. |
| `owner-gated-staging` / `owner-gated-production` | No runnable verification commands or execution worktree. Separate live authorization must pin scope, action, actor and required evidence. |
| `planning-only` | Draft package entry. Review and authorize its execution class before releasing it into the implementation queue. |
