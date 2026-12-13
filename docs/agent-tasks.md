# Olympus agent tasks

The read-only reconnaissance wave follows Phase 0. These tasks use the same assignments in Codex and Claude Code.

## Shared task contract

Each assignment carries **ID, objective, read/write scope, inputs, acceptance checks and stop conditions**. The report carries **task ID, result, evidence with repository paths or test output, open questions, and any unverified claims**. A client adapter chooses a compatible runtime and model. The acceptance checks and authorization do not change between clients.

For the tasks below, the write scope is the task report only. Do not fetch secret values, apply infrastructure, update production, or change credentials. Report a permission blocker by naming the operation and account or identity class, without copying credentials, state contents or resource values. If an authoritative result is unavailable, state the remaining unknown. Each report must cite evidence that another agent can recheck.

## Tasks ready to run

| ID | Assignment and read scope | Acceptance checks and stop conditions | Role / tier |
|---|---|---|---|
| R01 | Map the existing Constant Learning release path from `.github/workflows`, `k8s` and deployment docs. | List each trigger, target and image reference, including manual or legacy paths if present. Identify any production trigger that could bypass Olympus. Distinguish files from live rules. | Explorer / fast, then independent reviewer / judgment for the gate |
| R02 | Inventory Helios namespace ownership, shared dependencies and Terraform state readers from tracked configuration. | Produce a path-to-owner table and identify existing shared namespaces and resources that must survive a cutover. Flag state access and migration risks. Never run apply or read state contents. | Explorer / fast, infrastructure reviewer / judgment |
| R03 | Check access for the pilot using existing GitHub, Kubernetes, Infisical and personal Azure identities. | Report verified vs blocked operations per identity, with staging scope and next action. Check metadata only. Stop if the Azure account or Infisical organization cannot be confirmed. | Operator / balanced |
| R04 | Define observable staging readiness for Constant Learning from the local deployment files and an owner-approved test account. | Specify the namespace, secret binding, test bot, isolated data, URL or internal endpoint and one user journey with expected assertions. Mark inferred or unavailable inputs. | Test designer / balanced |
| R05 | Compare the local Codex and Claude Code execution interfaces on shared synthetic fixtures in Olympus. | Produce a compatibility matrix for accepting one Markdown task and returning the same evidence report. Record installed model IDs, permissions and exit behavior without using live workloads. Leave unverified adapters marked unknown. | Explorer / fast for discovery, implementer / balanced for the fixture design |
| R06 | Review the pilot readiness reports together. | Cite at most three blocking findings, expected impact and a concrete verification step for each. Check staging isolation, digest-based approval and access separation. An independent reviewer should not author the underlying reports. | Reviewer / judgment |

Run R01–R06 in ID order after Phase 0. R06 reviews the earlier reports. Use the [shared completion rules](implementation-plan.md#one-task-at-a-time).

| Card | Status | Evidence or blocker |
|---|---|---|
| R01 | todo | |
| R02 | todo | |
| R03 | todo | |
| R04 | todo | |
| R05 | todo | |
| R06 | todo | |

## Model routing

| Tier | Typical work | Claude Code starting point | Codex starting point |
|---|---|---|---|
| Fast | Read-only inventory, navigation, fixture checks and extracting CI facts | Haiku | Luna for routine scans; Terra for visual or computer-use checks |
| Balanced | Bounded implementation, test authoring and investigation with known scope | Sonnet | Sol |
| Judgment | Review migration and authorization decisions, evaluate an ambiguous failure, independently review production gates | Opus when warranted, Sonnet for narrower reviews | Strongest available judgment model that meets the task, using higher reasoning where warranted |

These are initial routing recommendations, not hardcoded model IDs or a claim that both local subscriptions expose every tier. The executor verifies actual names at dispatch. Route by evidence: start with the cheapest suitable model, check the task acceptance criteria, and escalate when evidence is incomplete, a test remains unresolved after a targeted retry, or the task crosses an infrastructure or authorization boundary. Compare accepted results, reruns, latency and spend on common fixtures before making any policy automatic.
