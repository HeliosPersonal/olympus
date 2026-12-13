# Portable task execution contract

## Input to either client

Pass the same Markdown task, repository paths, revision and references. Use the role/tier as an execution hint and resolve the available provider model at dispatch. A human owner or orchestrator defines allowed tools and mutations before execution. User and repository instructions apply in both clients.

```text
Task: <feature>/<id>
Repository and base revision:
Task branch: task/<feature>-<id>
Objective:
Allowed reads and writes:
Inputs and references:
Acceptance criteria and verification commands:
Stop conditions and recovery checkpoint:
```

The client must stop before an out-of-scope repo change, credential use that has not been verified for the target, production action without the referenced approval, or a retry that would cross the assigned budget. Return which condition fired. Scope changes belong with the orchestrator and owner.

## Output from either client

```text
Task: <feature>/<id>
Result: passed | blocked | needs-review
Artifacts: <relative paths, commit SHA, CI run references, or none>
Verification: <command / check, exit or status, and relevant observed output>
Skipped or unavailable: <check and reason, or none>
Checkpoint: <last durable reference, or none>
Follow-up: <question or finding with source, or none>
Usage: <runtime, resolved model, attempts, elapsed, token/cost source or unavailable>
```

Use a separate test author and retain the failing result with a protected test snapshot before assigning implementation. The implementation client does not own those acceptance tests. A clean-context reviewer verifies the diff independently, preferably in the other client for authorization, delivery and migration changes. [Operating guide](sdd-operating-guide.md)

The orchestrator validates these fields and the task's acceptance evidence. Invalid or missing evidence is reviewable and does not become an approval. A tool call returning success is not by itself evidence that an external outcome occurred. Use redacted results and exact immutable references so another client can resume independently.

## Pilot calibration

Run both clients against the same immutable synthetic fixture with the same permissions, timeout and acceptance checks. Use a fresh checkout for each write-enabled fixture. Score the observed artifact and tests before considering model usage. A scope violation or an incorrect acceptance report fails the fixture regardless of price. Runs with provider failures stay visible as failures with their cost and reason.

| Fixture | Start with | What to compare |
|---|---|---|
| Find release entry points in a synthetic repository | Fast tier | Complete trigger inventory, correct paths, no mutations |
| Repair a small deterministic regression | Balanced tier | Correct patch, passing tests, no unrelated diff, checkpoint evidence |
| Review contradictory deployment evidence | Judgment tier | Detect mismatched revision or digest and hold promotion |
| Navigate or inspect a fixed browser flow | Visual fast tier when available | Find the intended control and describe the observed state |

Capture client version, actual model, effort, duration, retries and available usage data. Rerun the fixtures whenever a role profile, model or prompt revision changes (ARCH-22). Run a small paired trial before selecting a default; document how many outcomes the recommendation covers. Escalate from the lowest suitable tier based on failed acceptance or missing evidence, and keep the original attempt in the comparison.
