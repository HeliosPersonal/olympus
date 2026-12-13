# Route an Olympus task to its repository

The shared Olympus catalogue contains tasks for Olympus, Helios and Constant Learning. The standard SDD implement engine resolves paths within one checkout, so sending it a mixed manifest would give the worker the wrong repository for some cards.

## Resolve the destination

From the Olympus checkout, print the route for a single task.

```sh
node tools/sdd/task-route.js helios-delivery T4
```

With the usual sibling checkouts, the command verifies the owning repository's `HeliosPersonal` GitHub origin and returns a pinned local Git revision, source checkout, exact card, write-path hints, staged SQL inputs, execution class and verification commands. It does not create a worktree, launch an agent, apply migrations or run any of the listed commands. Use `--workspace` to point to a different directory containing the three canonical checkouts.

| Feature and tasks | Checkout |
|---|---|
| OpenObserve migration T1 | `olympus` (read-only inventory) |
| OpenObserve migration T2–T6 | `infrastructure-helios` (T2–T3 fixtures, T4 authorized staging, T5–T6 authorized production and retirement) |
| Helios delivery T2–T3 and T5–T7 | `infrastructure-helios` |
| Helios delivery T4 and production promotion T5 | `constant-learning` |
| Production promotion T4 | `infrastructure-helios` |
| Helios delivery T1 and T8, and production promotion T1–T3 and T6–T8 | `olympus` |
| All other catalogue features | `olympus` |

An added card in either mixed-repository feature needs an explicit route. A feature manifest's `files_hint` uses paths relative to its routed checkout. SQL inputs in the catalogue are the exception. They are read from Olympus and promoted verbatim into the owning repository's `migrations/` by the migration task. Apply the durable execution pair before the staging evidence pair and the staging evidence pair before production promotion. Reverse that order for rollback on the fixture database.

## Keep the worker in the routed checkout

1. Select the next card from the [single-task queue](implementation-plan.md#one-task-at-a-time), confirm prerequisites in the manifest, and record its start before dispatch. Create a dedicated worktree in the routed repository at the base revision. Choose the feature branch according to the repository instructions. Keep existing uncommitted changes in the user's original checkout.
2. Run the resolver again with the same full `--base` SHA and `--checkout` set to the absolute path of the new linked worktree. The resolver rejects the original checkout, wrong repository, different HEAD, existing changes, and scope paths that already resolve outside the worktree.
3. Give Codex or Claude Code the same [task packet](task-execution-contract.md). Set the client's working directory to the verified worktree. Apply actual capability restrictions externally. The JSON write paths are inputs to those restrictions and reviewer checks. The resolver does not sandbox a worker.
4. Use the SDD test-author, implementer and review workflow for the individual card. First make its focused test fail for the intended missing behavior, then run the scoped implementation and verification before marking the task complete. Never invoke the mixed manifest as a write-enabled batch from Olympus. Confirm the resulting diff remains in the routed worktree and permitted paths.
5. For fixture-only cards, run the listed build and verification commands from the routed checkout. The workflow fixture locations are `tests/delivery/test_*.py` in Helios and `tools/deployment/test_*.py` in Constant Learning. The card adds its fixture if the directory does not yet exist. Report actual output, including gated or skipped checks. Olympus unit and browser tests live under `tests/`. The unit command also recognizes the `test/` paths used by older task plans. Run Playwright specs through the E2E command.
6. Record the outcome and evidence in the shared Olympus task manifest and tracker before dispatching another card.

The `planning-only` class identifies a draft product dossier, returns no runnable commands and rejects execution worktree verification. The `metadata-only`, `owner-gated-staging` and `owner-gated-production` classes also return no runnable commands. Owner-gated live operations require the approved identities, bindings and exact release evidence specified in the relevant task. A clean local route or passing fixture is insufficient for live authorization.
