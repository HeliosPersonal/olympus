# F04 — Proposed portfolio layout and naming

Basis: [identifier inventory](inventory.md), [deployment ownership](deployment-ownership.md), [refactoring findings](refactoring.md) and [target architecture](../ad.md). These are proposed destinations and synthetic descriptors for local validation. Current release workflows, state keys and live bindings remain the baseline until the relevant cutover is approved.

## Naming and ownership

- Use lowercase ASCII kebab case for application repository slugs, checkout directory names and project path segments (`^[a-z0-9]+(?:-[a-z0-9]+)*$`). Prefer matching names for discovery. Persist immutable GitHub repository ID, Olympus project ID, canonical owner/slug, local checkout path and pinned ref as separate fields. An alias must resolve to the already confirmed repository ID; an ambiguous or changed origin is blocked.
- Register each cluster once by stable ID (`helios`). Use lowercase kebab case for environment IDs. Store environment inventory separately from the ordered workflow selection. New projects default to `staging` and `production`; one-target and custom inventories are supported. Production retains owner approval and eligible bound evidence regardless of label or position. A production-only workflow with no equivalent verification policy remains unavailable for live writes.
- Store environment registrations at `projects/<project-slug>/environments/<environment-id>/target.json` in Helios Git and maintain `platform/clusters/<cluster-id>/` as the proposed cluster configuration home. Canonical relative paths must stay under those roots. Declared namespaces use `<project-slug>-<environment-id>` by default and must fit a 63-character DNS label. A namespace, provider workflow and ref, Kubernetes grant, Infisical project/environment/path, and approval class are explicit bindings. No credential values belong in a descriptor.
- App repositories retain app source, workload overlays, smoke profiles and producer CI. Helios Git owns deployment intent, and GitHub Actions applies it through a scoped workflow. Preserve an independently reviewed Azure backend key, Terraform addresses and output consumers when reorganizing files.

## Current → proposed map

| Current reference | Proposed destination | Boundary |
|---|---|---|
| `HeliosPersonal/infrastructure-helios`, sibling checkout `infrastructure-helios/`, Olympus route key `helios` | Optional remote and checkout slug `infrastructure`; stable route key and provider repository ID | Record remote, checkout and route identities separately. Keep today’s remote until the owner decides using the packet below. |
| Helios `terraform/`, `.github/workflows/deploy.yml`, Azure key `infrastructure-helios.tfstate` | `platform/clusters/helios/` as a proposed declarative home | Existing Terraform working directory, backend key, addresses, outputs and trigger filters remain active until rehearsed. A repository rename never changes state identity. |
| Constant Learning staging template `k8s/overlays/staging/` targets `apps-staging` | Keep app overlay in its repository; proposed Helios target `projects/constant-learning/environments/staging/target.json`, namespace `constant-learning-staging` | Synthetic or verified bindings only. The existing main-to-production workflow cannot act as the proposed build-only staging producer. |
| Constant Learning production overlay and `apps-production` | Proposed explicit `projects/constant-learning/environments/production/target.json` with **EX-01** | Preserve existing prod host, ingress, TLS, state consumers and namespace pending separate production transition. |
| Overflow shared roots and `apps-staging`/`apps-production`; Alloy namespace/label filters | Explicit project target descriptors when individually onboarded; existing app Terraform state and telemetry keep their owners | **EX-02** preserves known shared bindings. Changing names alone cannot isolate the two environment jobs or qualify telemetry on a new namespace. |
| Olympus rehearsal IDs `learning`, `helios` and existing repo identifiers | Stable project IDs plus reviewed explicit repository registration | Existing fixtures retain IDs and rehearsal status. A normalized slug does not authorize or convert rehearsal data to live data. |

## Exceptions and expiry

| ID | Owner and rationale | Exit gate |
|---|---|---|
| EX-01 | Constant Learning release owner keeps the production namespace, DNS/ingress and Overflow-supplied TLS reference during staging rehearsal. | Replace only after a production-authorized migration, verified consumers and rehearsed recovery. An unreviewed exception leaves production writes disabled for the new path. |
| EX-02 | Helios and Overflow operators keep `apps-*`, current Terraform root/state and Alloy settings until scope-specific readiness is known. | F05 proves the new staging producer and rollout cannot reach the shared-root/production paths, and F06 rehearses compatibility before an authorized change. |
| EX-03 | Platform operator keeps legacy Terraform working directory and Azure state key while deciding on layout and repository slug. | A directory migration preserves working-directory and path-filter behavior and proves no unexplained replacement or deletion. A change to the backend itself requires its own state migration decision. |

For every exception record the binding actually used, owner, reason, and exit gate. Recheck exceptions when bindings change. Unknown ownership, grant, namespace or target fails closed for the affected write and remains visible as pending evidence.

## Remote rename decision packet

- **Recommendation:** keep `HeliosPersonal/infrastructure-helios` through the fixture proof. Consider `HeliosPersonal/infrastructure` after compatibility and rollback evidence. The benefit is a portfolio name that remains valid if platform and cluster count grow. Retaining the old slug avoids immediate consumer churn and does not prevent adopting descriptors.
- **Inspect before approval:** confirm target slug availability and the same provider repository ID under any proposed alias. Enumerate Olympus routes and pinned origins, sibling worktrees/remotes, GitHub workflow references and rules, runner and integration repository allowlists, external links and package/evidence URL assumptions. Verify before relying on redirects. Preserve Azure state address/output references, GHCR identities, ingress/TLS and observed evidence scopes unless separately authorized.
- **Rehearse and recover:** F06 tests old and proposed descriptor lookups against the same immutable repository identity, deployment consumer and workflow references, and a return to the last verified descriptor. Missing identity, scope mismatch, broken consumer, unavailable name or destructive plan blocks approval. If changed remotely later, the owner coordinates a rollback or corrective alias with verified provider checks. Hold write routes until the previously approved identity and consumer bindings reconcile.
- **Owner decision:** retain now or authorize a later remote rename after F06 evidence and maintenance window. No remote rename, workflow trigger, Terraform plan or live binding change ran in F04.

## Local descriptor evidence

[Examples](examples/targets.json) use fake repository IDs and explicit fixture-only grants. The two representative cases are a default `staging → production` selection and a production-only inventory with an equivalent policy required and live writes disabled. The former demonstrates a declared legacy exception; neither constitutes a live binding. Local static checks exercised name and path fit, distinct IDs, allowed references and ordering, namespace length, presence of provider/environment-specific scope, retained backend identity and production policy. The check passed both descriptors and all three environment bindings. It rejected 12 malformed variants, including a bad slug, path traversal, unknown and reordered targets, an omitted exception, an overlong namespace, a changed backend key, missing production approval, live mode enabled on a fixture, a duplicate repository ID, a bad secret path and a staging producer pointed at `main`. No production code, provider probes or live permissions were changed or verified.
