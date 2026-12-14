---
status: Living
updated_at: "2026-12-13"
---

# Olympus context

## Glossary

- Approval — the owner's decision authorizing one exact production candidate, target, evidence revision and promotion.
- Attempt — one fenced execution of a ready step by one worker or agent Job. Not a run or a retry policy.
- Candidate — a build output with a verified producing revision and immutable image digest.
- Checkpoint — a durable artifact or confirmed operation reference from which work can resume.
- Context pack — a read-only explorer's record of the files, conventions, test commands and decisions relevant to a task, pinned to a source revision. Not the analyst brief.
- Decision inbox — the owner's list of pending decisions, derived from waiting `human` steps, blocked runs and parked quota and delivered to the portal and the Telegram bot. Not a notification log.
- Deployment target — a project-scoped environment with a Kubernetes binding that can be selected in a workflow.
- Discovery revision — the commit inspected when Olympus previews a repository import.
- Execution-semantics version — the orchestrator behaviour a run is pinned to. Not the application release version.
- Finding — an actionable observation linked to the task, run, attempt and supporting evidence.
- Incident — a deduplicated environmental signal that can be investigated and linked to backlog work.
- Lease — a time-limited claim on a ready step, carrying a fencing token that rejects writes from older claims.
- Node kind — the published type of a workflow node: `agent`, `llm`, `gate`, `human`, `wait`, `join` or `operation`.
- Oracle review — the independent `agent` review step that checks the paired Developer and QA verdict and its evidence before CI and release gates. Not the QA role.
- Provider account — one owner-held Claude or Codex subscription, or later an API key, with its billing mode and concurrency limit. Not a model or a runtime.
- Ready step — a workflow step whose dependencies are satisfied and that waits in the PostgreSQL queue for a claim.
- Release evidence — a record tying an authorized workflow and observed deployment to an exact candidate and target.
- Role profile — an immutable published revision of a role's instructions, model, effort, tools and budget. Not the repository's `AGENTS.md`.
- Run — one execution of a backlog task against immutable workflow, source and target bindings.
- Run base revision — the commit resolved from the registered branch when a new run starts.
- Signal — an approval or authenticated producer callback recorded in the signal inbox and correlated to one waiting step.
- Staging verdict — a version-bound decision derived from verified rollout, project-specific smoke and a complete observation window.
- Workflow revision — an immutable published workflow graph that a run pins. Not a draft.

## Invariants

- Helios records desired deployment state. GitHub Actions applies it.
- A project can register environments independently of the environments selected in its deployment chain.
- Only a valid owner decision for the exact candidate authorizes production.
- Codex and Claude Code use the same task and evidence contract.
