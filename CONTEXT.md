---
status: Living
updated_at: "2026-12-12"
---

# Olympus context

## Glossary

- Approval — the owner's decision authorizing one exact production candidate, target, evidence revision and promotion.
- Candidate — a build output with a verified producing revision and immutable image digest.
- Checkpoint — a durable artifact or confirmed operation reference from which work can resume.
- Deployment target — a project-scoped environment with a Kubernetes binding that can be selected in a workflow.
- Discovery revision — the commit inspected when Olympus previews a repository import.
- Finding — an actionable observation linked to the task, run, attempt and supporting evidence.
- Incident — a deduplicated environmental signal that can be investigated and linked to backlog work.
- Release evidence — a record tying an authorized workflow and observed deployment to an exact candidate and target.
- Run — one execution of a backlog task against immutable workflow, source and target bindings.
- Run base revision — the commit resolved from the registered branch when a new run starts.
- Staging verdict — a version-bound decision derived from verified rollout, project-specific smoke and a complete observation window.

## Invariants

- Helios records desired deployment state. GitHub Actions applies it.
- A project can register environments independently of the environments selected in its deployment chain.
- Only a valid owner decision for the exact candidate authorizes production.
- Codex and Claude Code use the same task and evidence contract.
