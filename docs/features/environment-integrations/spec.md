---
status: Draft
ticket: W04
---
# Specification — Environment and integration administration

## 1. Context
Trace PR-01, PR-02, PR-03, PR-09 and PA-02, PA-04, PA-06, PA-10 through the [PRD](../../prd.md) and [product acceptance](../../product-acceptance.md). [Helios delivery](../helios-delivery/sad.md), [provisioning](../project-provisioning/sad.md), [production promotion](../production-promotion/sad.md), W01 access and [F02 ownership](../../foundation/deployment-ownership.md).

## 2. Constraints
Use verified project scope and versioned data. Readers receive scoped redacted projections. Missing dependencies block the affected command. Decisions that confer external authority remain governed by their upstream owners.

## 3. Goals and exclusions
Manage stable project bindings and integration capabilities. Give approved identities and agents tightly scoped diagnostics and Infisical operations. Keep production approval tied to effective policy and exact evidence. Environment retirement is a metadata transition. It must not destroy provider resources. App or agent identities do not gain access to Azure apply credentials, Kubernetes secrets or unrestricted execution.

## 4. User stories
- **US-01.** As an owner I can register, revise or retire an environment while retaining historical evidence.
- **US-02.** As an owner I can verify integration capabilities and approve a scoped operation.
- **US-03.** As a scoped operator or delegated agent I can run diagnostics or requested secret operations. Observers see redacted status only.
- **US-04.** As release owner I can assess substitute proof for a production-only candidate before making a separate decision.

## 5. Acceptance criteria
| ID | Story and category | Given, when and then |
|---|---|---|
| AC-01 | US-01 · happy | Given an onboarded project with positive binding evidence, registering staging, production or a custom environment preserves distinct stable identity and versioned namespace, secret reference and deployment policy. It performs no deployment. |
| AC-02 | US-01 · invariant | Given an active run or production claim references the binding, retirement or rebind is rejected. Later revisions retain history, and relabeling production leaves its protection intact. |
| AC-03 | US-02 · cross-context | Given scoped GitHub, Kubernetes, Infisical or personal Azure integrations, a probe distinguishes verified, restricted, expired, unavailable and unknown without writing. Revoked or cross-scope grants produce zero provider calls. |
| AC-04 | US-03 · authorization | Given a scoped diagnostic grant, read workload status or sanitized logs only within its target. Cross-namespace access and Kubernetes secret/exec requests are denied before provider invocation. Observer direct links remain scoped and redacted. |
| AC-05 | US-03 · error and recovery | Given a disposable test secret and dedicated allowed path, authorized create/read/update/delete use correct preconditions and audit no values. Matching replays reconcile the original operation. Conflicting revisions and prohibited paths, environments and providers do not write. |
| AC-06 | US-04 · policy | Given a production-only target, absent, superseded or mismatched scope, target, artifact or evidence revision blocks eligibility. Valid equivalent proof enables the exact manual decision. Relabeling, stale decisions and alternative provider paths cannot bypass approval. |
| AC-07 | US-02 · partial provisioning | Given a confirmed starter plan and separate explicit grant, create or reconcile exactly one authorized Infisical environment and reference without manipulating secret values. If an external create succeeds before its response is lost, retry returns that resource. A denied grant retains earlier starter steps and visibly blocks the Infisical step. |

## 6. Non-functional requirements
Denied attempts issue zero provider calls. Test secrets and credential sentinels occur zero times in logs, event payloads, ordinary UI, audit and model input. Mutations check references and commit atomically. Probes carry observed time and validity deadline.

## 7. Measures
Capture capability test status and age, revocations and blocked operations, retirement blockers, reconciled duplicates and ambiguous effects. Metrics do not turn reachability into write authority.

## 8. Open questions
- **Platform owner.** Verify canonical Kubernetes binding, personal Azure identity and F04–F06 transition evidence before enabling changed live targets.
- **Secrets owner.** Verify provider CAS or equivalent reconciliation support and approve a disposable isolated test identity and path before live writes. Keep unsupported preconditions blocked.
- **Release owner.** Verify an independent evidence producer, accepted profile, artifact binding and executable fallback before enabling live production-only. Run negative tests through all capable entry points.
