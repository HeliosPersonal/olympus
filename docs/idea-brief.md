---
status: Draft
owner: "Viacheslav Melnichenko"
updated_at: "2026-12-12"
depth: medium
---

# Idea brief — Olympus

## 1. Raw idea

Зараз я б дуже хотів, щоб ми спершу сконцентрувалися на big picture і от використали ці SDD плагін і його скіли. І пройшли весь етап оцей від інтерв'ю там до roadmap, а як воно, щоб ми бачили big picture. І потім уже пройшовши ці кроки, ми отримали кількість певну тасок і задач, які можна виконувати з допомогою AI. І вони, звісно, мають бути уніфіковані, тому що їх буде виконувати як кодекс, так і Claude на цій машині. Тому це супер важливо, щоб ці задачі були також універсальними і також важливо, щоб були правильно підібрані агенти під них. Тобто не треба скрізь давати там агентам можливість використовувати Sonnet чи Sol кодексу, оскільки якщо можна використати Teru чи Haiku, наприклад. Тобто ми маємо робити цю розробку і використовувати агенти дуже ефективно. Не жлобськи, але ефективно і в правильних місцях має бути Sonnet, а в правильних там Haiku. Це супер важливо

## 2. Problem

**Owner-reported.** The owner wants one portal for developing, releasing and maintaining personal projects. A task should move from the project backlog through agent work, tests and selected deployment targets, with visible evidence, costs, checkpoints and feedback. The owner needs to see which version is ready to release and intervene when an agent requests a decision or production approval. The portal should onboard an existing repository and, later, create a repository and environment bindings for a new application from a short brief.

**Source-verified.** The existing UI demonstrates those flows. The browser advances its auto-run, and release and execution data are simulated. The first real pilot must run independently of the browser and connect task, CI and release evidence.

## 3. Users

The owner administers projects, starts tasks and approves production. Observers inspect projects, delivery evidence and audit history. Codex and Claude Code are execution clients on the owner's machine. A task contract needs the same meaning in both clients.

## 4. Why now

The owner approved an infrastructure-first pilot and created Olympus as a separate project. The next decision is what demonstrable slices must precede the first real staging run. No deadline was set.

## 5. Out of scope

- Planning Poker integration and a Jira clone were explicitly deferred. The project needs its own focused backlog and task history.
- The first live pilot is Constant Learning. A multi-project production migration is outside that pilot.
- The initial delivery mechanism is GitHub Actions. A GitOps controller can be considered through a later decision.

## 6. Risks

| Claim or question | Evidence class | Source | Finding and limit |
|---|---|---|---|
| A legacy production path may bypass Olympus | source-verified | [Constant Learning CI](../../constant-learning/.github/workflows/ci-cd.yml#L71) | A push to main can trigger production. Verify the actual enforced gate and all entry points before promotion. Independent interview critique confirmed the trigger. |
| A declared staging overlay is insufficient evidence of private staging | source-verified | [Deployment notes](../../constant-learning/docs/deployment.md#L56), authenticated Infisical MCP check in the planning thread | The repository describes a staging overlay. Infisical returned `Environment with slug 'staging' not found` for Constant Learning. No live staging path was validated. |
| State access and deployment authority could be conflated | source-verified | [Helios example](../../infrastructure-helios/examples/project-integration/data.tf#L7), [Azure backend](../../infrastructure-helios/terraform/provider.tf#L7) | The example reads shared state and connection outputs. The correct Azure identity and backend access still need verification. Audit permissions and replacements before any migration. |
| Agent results may look durable while execution depends on the client | source-verified | [Prototype run trigger](../src/main.jsx#L500), [run snapshot](../src/workflow/engine.js#L83) | The demo uses a browser timer. Recoverability and side-effect reconciliation need a live pilot check. |
| A cheaper model may meet the task's acceptance criteria | assumption | Owner requested cost-effective routing | Compare measured acceptance, elapsed time and spend on the same fixtures before promoting any model to the default for a role. |

## 7. Recommendation

**Owner decisions.** Olympus is the portal. Helios is the source of desired deployment state. GitHub Actions applies it for the first pilot. Rework of the current infrastructure is allowed and comes first. Constant Learning is the pilot. Environments and the ordered subset used by a pipeline are project settings. Staging and production are defaults, production promotion is manual, and existing projects can have one target. Codex and Claude Code consume the same task contracts.

**Pilot proof.** Start one Constant Learning backlog task, close the portal, and later inspect the version deployed to isolated staging, its end-to-end result and the related cost and audit trail. Production then requires an explicit approval for that same version. Each stage can return feedback to the task. The first staging proof is a milestone by itself.

**Outcome: ready-for-roadmap.** The intended slices can be ordered now. The facts in §8 remain gates for live work.

## 8. Open questions

| Unknown | Consequence | Verification or decision | Owner |
|---|---|---|---|
| Which Azure identity and cluster runner have the required scoped access? | Blocks live foundation changes | Verify repository, cluster, Infisical and personal Azure backend separately with metadata checks and a read-only plan | Owner and agent |
| Which exact staging bindings are available? | Blocks the staged rollout | Verify a separate namespace, bot, data, secret path and ingress or approved test endpoint | Agent |
| Which transitions must reject a production promotion without approval? | Blocks real production | Map all release entry points and test denial plus exact digest promotion | Agent |
| What feedback can agents automatically rework, and what needs a new linked issue or owner decision? | Blocks the write-enabled feedback policy | Choose escalation conditions and a retry/rework budget during specification | Owner |
| Which models meet the acceptance threshold on each client? | Blocks automatic model routing | Compare both clients on shared fixtures and record models the installed client actually accepts | Agent |
