---
status: Draft
owner: "Olympus owner"
updated_at: "2026-12-27"
depth: "medium"
---

# Idea brief — Remaining Olympus card readiness

## 1. Raw idea

> збери інфу і побрейншторми над можливиси рішеннями по цим питанням. Треба щоб всі картки були розблочені і готові до виконання

## 2. Problem

The owner wants each unfinished card outside agent-delivery to have an executable contract. The release work depends on a working first backup, an approved identity transition, verified workload isolation and a bounded first live agent run. Portfolio expansion needs a second-project choice and reviewed promotion contracts.

## 3. Users

The Olympus owner, release operators and the agents who prepare, implement and review cards.

## 4. Why now

The owner wants remaining planning blockers resolved before card execution. No external deadline was stated.

## 5. Out of scope

Editing agent-delivery cards or performing live actions during this interview. Existing approval boundaries continue to apply.

## 6. Risks

- Source-verified. The backup script reads the migration ledger before publishing its manifest. The existing query failed on disposable PostgreSQL with an empty Olympus schema. [Backup script](../deploy/docker/backup/backup.sh)
- Unknown. The historical Infisical inventory identifies shared access. The owner must confirm current consumers before any rotation. [Topology inventory](foundation/topology-reconciliation.md)
- Source-verified. First live agent dispatch depends on the independent agent-delivery gate. [T17 prerequisites](features/constant-learning-poc/tasks/t17.md#prerequisites)

Independent review identified three contract gaps. T13 still has conflicting rotation and rollback text and a contradictory legacy verdict. T14 depends on an installed policy with no assigned delivery step. T17 needs an exact timeline linking the approved 30 minutes for the agent stage, separately approved calibration and the 60-minute grant.

## 7. Recommendation

Owner accepted a separate fixture card in Olympus for the first backup, restore and ordinary migration gate. Its proof becomes a prerequisite for PoC T12. A one-off Helios job would add a second procedure to maintain.

Owner accepted phased Infisical rotation. Move Constant Learning to its scoped read-only identity, verify the workload, then rotate the shared credential after each confirmed consumer is accounted for.

Owner accepted keeping the current namespace for the first isolation proof, with a separate Helios fixture card to render and test the policy. T14 owns the separate live installation approval and evidence. A failed enforcement proof leads to planning a dedicated namespace.

Owner accepted a documentation-only README change as the first Constant Learning run: one active Job and one attempt each for Developer and QA. Both roles share 30 minutes including queue time. Issue the 60-minute grant after inputs and approvals are ready and require at least 30 minutes left before starting. Use 50,000 accounted tokens as the threshold before another attempt. The threshold is evaluated between attempts and usage in an active Job may exceed it. The live authorization and gate evidence remain outstanding.

Owner selected a new small project with separate staging and production as the second portfolio project. It gives the portfolio exercise a new project alongside the existing Constant Learning project.

Owner accepted archiving, revoking bindings and removing artifact and transcript files while retaining minimal run history and audit. Portfolio AC-14 needs to reflect this decision, including how restored backups respect a completed deletion.

Owner chose dedicated Olympus API keys for MCP. The eventual contract must define issuance, expiry, project binding, draft-only permissions and revocation. MCP receives no authority to start work or grant approvals.

Outcome: needs-evidence. The accepted choices are recorded in [ARCH-48–53](architecture-decisions.md#accepted-on-2026-12-27).

## 8. Open questions

- Current credential consumers and enforceable workload restrictions. Owner provides the current inventory, and the card author and an independent reviewer verify the proposed controls.
- The first-run base and exact README edit must be pinned during card preparation. The owner supplies the separate live gate result and authorization.
- Portfolio repository and resource names need to be fixed in the provisioning plan. The API key and archive contracts need design and independent review. Prepare the downstream portfolio cards for promotion under the existing PoC T16 dependency.
