# Topology reconciliation: Constant Learning production-only route

Card: `docs/features/platform-foundation/tasks/t1.md` (platform-foundation/T1, AC-01).

## 1. Header

- Observation date (UTC): 2026-12-16
- Operator: fast-tier explorer (Claude Code, `haiku`) for platform-foundation/T1
- Statement: read-only, no live writes. No `kubectl`, Terraform, GitHub write, workflow dispatch, secret value or Terraform state content was read. Read-only `gh api`, `dig +short`, `git` and file reads were used.
- Card branch base: `4422d9c77d3e5786128d73ea1cd52ddc715bd1ac`.
- Olympus local `HEAD` at observation time: `dfed8e516b2f3586c49c2d38b39e7d573342432f` (the `chore: start platform-foundation/T1` commit on the card branch). This `HEAD` moves as the branch gets commits; the value above is pinned to the observation time.
- Citation format: `` `<checkout>/<path>:<line>` ``, where `<checkout>` is `infrastructure-helios`, `constant-learning`, `overflow` or `olympus`, relative to `/Users/vmelnichenko/personal/`. Ranges `:a-b` cite the first line of the range.

## 2. Dependency matrix (Q1)

| GitHub slug | Checkout | Local `HEAD` (`git rev-parse HEAD`) | Cached `origin/main` | GitHub `main` (`gh api repos/<slug>/commits/main`) | F01 baseline | Drift in watched paths (`git diff --name-only <baseline> HEAD -- .github k8s terraform tools/deployment`) |
|---|---|---|---|---|---|---|
| `HeliosPersonal/infrastructure-helios` | `infrastructure-helios/` | `ef6d2b4000ccda70283d312373c792fffb912f2a` | `f8e29556cc867715b8815c3f7de2f4ed9f08f282` | `f8e29556cc867715b8815c3f7de2f4ed9f08f282` | `ef6d2b4000ccda70283d312373c792fffb912f2a` (`ef6d2b4`) | none |
| `HeliosPersonal/constant-learning` | `constant-learning/` | `c4a8f6acfade002ee713a7dae3f83b0c6406a5fd` | `721adb1bee0536c55bf2b02755ebd8501afac596` (stale) | `1805979c483f96b3767ae951f73bf68d81af5d5a` | `c4a8f6acfade002ee713a7dae3f83b0c6406a5fd` (`c4a8f6a`) | none |
| `HeliosPersonal/overflow` | `overflow/` | `efcd30a181d03d79146b297a3aa21b51275eb2cf` | `9d31c288284b3d2a0036bebb64809aafcd41e63e` | `9d31c288284b3d2a0036bebb64809aafcd41e63e` | `efcd30a181d03d79146b297a3aa21b51275eb2cf` (`efcd30a`) | none |
| `HeliosPersonal/olympus` | `olympus/` (this repository) | `dfed8e516b2f3586c49c2d38b39e7d573342432f` | `4422d9c77d3e5786128d73ea1cd52ddc715bd1ac` | `4422d9c77d3e5786128d73ea1cd52ddc715bd1ac` | `c0bc03056672d7e3668f91062d626e9e08d4b071` (`c0bc030`) | none |

Notes:

- All 40-hex SHAs resolved. No `HOLD` row is needed for SHAs because every `gh api` call returned a commit.
- Current means the local `HEAD` of each checkout at the observation time; where the GitHub `main` SHA differs, both are recorded and the facts below are cited from the local `HEAD`, which equals the F01 baseline for the three siblings.
- The cached `origin/main` of `constant-learning` (`721adb1`) lags GitHub `main` (`1805979`). It was not refreshed because this card does not fetch into sibling checkouts.
- Remote drift that does not change a cited fact:
  - Helios GitHub `main` is 3 commits ahead of local `HEAD`. Changed files: `terraform/variables.tf` (hunk at line 236 onward, 4 lines added and 4 removed) and `terraform/terraform.tfvars.example` (4 and 4). Neither file is cited in this document, and the hunk does not touch `variables.tf` lines 27 to 30 cited by F01.
  - `constant-learning` GitHub `main` (merge of PR #5, `fix/db-infisical-resilience`) and `overflow` GitHub `main` (4 merge commits, last `9d31c28`): the compare API reports 0 changed files against local `HEAD`, so the trees are identical.
- F01 recorded Olympus GitHub `main` as `83014b0e` on 2026-12-12. The observation above is `4422d9c`. This is a later state, not a cited-fact drift.
- Local working trees: `infrastructure-helios`, `constant-learning` and `overflow` are clean. `olympus` has only the untracked `.codex/` directory.

## 3. Constant Learning production target (Q2)

| Item | Observed value | Citation | Card expectation | Result |
|---|---|---|---|---|
| Namespace | `apps-production` | `constant-learning/k8s/overlays/production/kustomization.yaml:3`, `constant-learning/tools/deployment/deploy.py:16` | `apps-production` | Confirmed |
| Deployment | `constant-learning` | `constant-learning/k8s/base/deployment.yaml:4` | `constant-learning` | Confirmed |
| Service | `constant-learning` (type `ClusterIP`) | `constant-learning/k8s/base/service.yaml:4`, `constant-learning/k8s/base/service.yaml:12` | `constant-learning` | Confirmed |
| Ingress | `constant-learning` (class `nginx`) | `constant-learning/k8s/overlays/production/ingress.yaml:4`, `constant-learning/k8s/overlays/production/ingress.yaml:6` | `constant-learning` | Confirmed |
| Container port | `8888` (`containerPort`, `ASPNETCORE_URLS` `http://+:8888`) | `constant-learning/k8s/base/deployment.yaml:26`, `constant-learning/k8s/base/deployment.yaml:31`; Service `port` and `targetPort` at `constant-learning/k8s/base/service.yaml:10-11`; Ingress backend at `constant-learning/k8s/overlays/production/ingress.yaml:22` | `8888` | Confirmed |
| Overlay path | `k8s/overlays/production` | `constant-learning/tools/deployment/deploy.py:119` | `k8s/overlays/production` | Confirmed |
| Image path | `ghcr.io/heliospersonal/constant-learning` (lowercased owner) | `constant-learning/.github/workflows/ci-cd.yml:24`, `constant-learning/.github/workflows/ci-cd.yml:49`, `constant-learning/tools/deployment/deploy.py:80` | `ghcr.io/heliospersonal/constant-learning` | Confirmed |

Additional facts used by later sections:

- The base image is a placeholder, `ghcr.io/GITHUB_USERNAME/constant-learning:SHA_REPLACED_BY_CICD` (`constant-learning/k8s/base/deployment.yaml:24`). `deploy.py` appends the digest-pinned `images:` entry and the commit and run-number annotations to the production overlay (`constant-learning/tools/deployment/deploy.py:122-127`).
- Replicas `1` and strategy `Recreate` (`constant-learning/k8s/base/deployment.yaml:10`, `:13`).
- `envFrom` Secret `constant-learning-infisical` (`constant-learning/k8s/base/deployment.yaml:42`). `deploy.py` creates it from the three GitHub secrets (`constant-learning/tools/deployment/deploy.py:109-110`).
- Staging overlay: `namespace: apps-staging` (`constant-learning/k8s/overlays/staging/kustomization.yaml:14`), `ASPNETCORE_ENVIRONMENT` `Staging` (`constant-learning/k8s/overlays/staging/patch-env.yaml:12`). No workflow or script applies this overlay (section 9).
- Live existence of the Deployment, Service, Ingress and the bootstrap Secret in `apps-production`: HOLD-01. Live Deployment annotations and run history: HOLD-16.
- The image is documented as a Public GHCR package (`constant-learning/docs/deployment.md:30`). Its visibility could not be read (HTTP 403, `read:packages` scope missing): HOLD-11.

## 4. DNS and tunnel (Q3)

| Item | Value | Citation | Status |
|---|---|---|---|
| Documented public host (`PUBLIC_HOST`) | `constant-learning.devoverflow.org` | `constant-learning/docs/deployment.md:54` | Documented. The repository variable `PUBLIC_HOST` exists (name observed through read-only `gh api`); its value was not read here. Value: HOLD-05. |
| Documented tunnel origin | `https://ingress-nginx-controller.ingress.svc.cluster.local:443` | `constant-learning/docs/deployment.md:54`; `infrastructure-helios/docs/CLOUDFLARE_TUNNEL.md` (Live configuration) | Documented in two places. The Helios record dated 2026-10-28 (configuration v13) has since been superseded by the live v14 read of 2026-12-15 (HOLD-06). |
| Documented origin server name | `devoverflow.org`, certificate verification on | `constant-learning/docs/deployment.md:54`; `infrastructure-helios/docs/CLOUDFLARE_TUNNEL.md` (Live configuration) | Documented. |
| Local HTTP ConfigMap | Not an effective route | `constant-learning/docs/deployment.md:54`; `infrastructure-helios/docs/CLOUDFLARE_TUNNEL.md` (ConfigMap is not the effective route) | The dashboard overrides the local ConfigMap. |
| Source conflict (resolved) | The setup table once said the public hostname URL is `…:80` | `infrastructure-helios/docs/CLOUDFLARE_TUNNEL.md` (Setup), merged in PR #7 (`2a5b137`) | Resolved: the setup table now says `…:443`, matching the dashboard (HOLD-06). |
| Public DNS answer | `dig +short constant-learning.devoverflow.org` returned two IPv4 answers: `104.21.52.253` and `172.67.206.21` | Command run in this card; no repository citation | Public answer only. The DNS record type and target are not proven offline: HOLD-07. |
| Cloudflare dashboard state (routes, origin, health) | Not readable offline | `infrastructure-helios/docs/CLOUDFLARE_TUNNEL.md` (Live configuration) | HOLD-06. |

The public Ingress host is the same value as the documented `PUBLIC_HOST`: `constant-learning/k8s/overlays/production/ingress.yaml:13` is a placeholder replaced by `constant-learning/tools/deployment/deploy.py:121`.

## 5. Infisical references (Q4)

Names and locations only. No values are recorded.

| Reference | Documented value | Citation | Live state |
|---|---|---|---|
| Site | `https://eu.infisical.com` | `constant-learning/docs/deployment.md:34`; `constant-learning/k8s/base/deployment.yaml:35` (`INFISICAL_SITE_URL`) | Grant and project state: HOLD-08 |
| Environment slug | `production` (the doc asks the operator to confirm the actual slug) | `constant-learning/docs/deployment.md:34` | Existence of the slug: HOLD-08 |
| Path | `/app` | `constant-learning/docs/deployment.md:34`; `constant-learning/k8s/base/deployment.yaml:37` (`INFISICAL_SECRET_PATH`) | HOLD-08 |
| Application key 1 | `CONNECTIONSTRINGS__CONSTANT_LEARNING` | `constant-learning/docs/deployment.md:38` | Key presence: HOLD-09 |
| Application key 2 | `TELEGRAM__BOTTOKEN` | `constant-learning/docs/deployment.md:39` | HOLD-09 |
| Application key 3 | `TELEGRAM__SECRETTOKEN` | `constant-learning/docs/deployment.md:40` | HOLD-09 |
| Application key 4 | `TELEGRAM__WEBHOOKURL` (must equal the public host) | `constant-learning/docs/deployment.md:41` | HOLD-09 |
| Application key 5 | `TELEGRAM__MINIAPPURL` | `constant-learning/docs/deployment.md:42` | HOLD-09 |
| GitHub secret name | `INFISICAL_CLIENT_ID` | `constant-learning/docs/deployment.md:25`; `constant-learning/.github/workflows/ci-cd.yml:98` | Name observed in repository secrets (read-only `gh api` name list). Value not read. |
| GitHub secret name | `INFISICAL_CLIENT_SECRET` | `constant-learning/docs/deployment.md:26`; `constant-learning/.github/workflows/ci-cd.yml:99` | Name observed. Value not read. |
| GitHub secret name | `INFISICAL_PROJECT_ID` | `constant-learning/docs/deployment.md:27`; `constant-learning/.github/workflows/ci-cd.yml:100` | Name observed. The project ID value and identity grants: HOLD-08. |
| Bootstrap Secret name | `constant-learning-infisical` with the three `INFISICAL_*` keys | `constant-learning/tools/deployment/deploy.py:109-110`; `constant-learning/k8s/base/deployment.yaml:42` | Live existence: HOLD-01 |
| Required mode | `INFISICAL_REQUIRED` = `true` | `constant-learning/k8s/base/deployment.yaml:33`; `constant-learning/docs/deployment.md:46` | Repository fact |

Other observations:

- The repository secret names observed through read-only `gh api` are `CONNECTIONSTRINGS__CONSTANT_LEARNING`, `IDENTITY__CONTENTEDITORTELEGRAMUSERIDS__0`, `INFISICAL_CLIENT_ID`, `INFISICAL_CLIENT_SECRET`, `INFISICAL_PROJECT_ID`, `TELEGRAM__BOTTOKEN`, `TELEGRAM__MINIAPPURL`, `TELEGRAM__SECRETTOKEN` and `TELEGRAM__WEBHOOKURL`. `KUBECONFIG` is absent (named lookup returned HTTP 404; observed 2026-12-16; see HOLD-03).
- `constant-learning/docs/deployment.md:30` says the workflow does not read `CONNECTIONSTRINGS__*` or `TELEGRAM__*` repository secrets. The workflow reads only the `INFISICAL_*` names (`constant-learning/.github/workflows/ci-cd.yml:98-100`), so this is consistent. The secret names are still present at repository level.
- The name `IDENTITY__CONTENTEDITORTELEGRAMUSERIDS__0` is not mentioned in any file under `constant-learning/`. It is an undocumented repository secret name for the owner to classify.
- The environment `production` has no environment-level secrets or variables (read-only `gh api` returned empty lists).
- `constant-learning/docs/deployment.md:34` documents the Infisical identity as having read access to the environment and path. Whether that holds: HOLD-08.

## 6. TLS (Q5)

The chain has three links.

1. Source (Helios, `infra-production`). Terraform creates Secret `cloudflare-origin` of type `kubernetes.io/tls` in namespace `infra-production`: `infrastructure-helios/terraform/ingress.tf:57` (resource), `:59` (name), `:60` (namespace). The certificate and key come from local files through `filebase64` (`infrastructure-helios/terraform/ingress.tf:65-68`). The contents are not read here.
2. Copy (Overflow, `apps-production`). Overflow Terraform reads the source Secret (`overflow/terraform/main.tf:24`, `:27` for namespace `infra-production`) and writes the same-named Secret into `apps-production`: `overflow/terraform/main.tf:49` (resource), `:52` (namespace from `local.namespace_production`). The namespace local comes from Helios remote state (`overflow/terraform/data.tf:41`). The copy is applied by Overflow's Terraform job (section 7).
3. Consumption (Constant Learning). The production Ingress uses `secretName: cloudflare-origin` (`constant-learning/k8s/overlays/production/ingress.yaml:11`) for the host in `:10`. The deploy script only checks that the Secret exists before any change (`constant-learning/tools/deployment/deploy.py:185`). The repository states the same (`constant-learning/docs/deployment.md:56`).

Documented, not verified: the origin certificate covers the apex and wildcard and expires on 2041-02-15 (`infrastructure-helios/docs/CLOUDFLARE_TUNNEL.md`, section Cloudflare Origin CA certificate). Certificate expiry from the live Secret, and the live Secret presence in `infra-production` and `apps-production`: HOLD-10.

## 7. Legacy deploy triggers (Q6)

| Trigger and workflow | GitHub environment | Approval gate documented | Can deploy to `apps-production` without owner approval | Notes |
|---|---|---|---|---|
| Push to `main`, `constant-learning/.github/workflows/ci-cd.yml` job `deploy-production` (`:4-6` trigger, `:74` condition, `:78` environment, `:82-84` concurrency, `:91-101` deploy step) | `production`. Observed through read-only `gh api` on 2026-12-16: no protection rules, `deployment_branch_policy` null, `can_admins_bypass` true. | None. `constant-learning/docs/deployment.md:52` says not to add required reviewers for automatic runs. `constant-learning/docs/deployment.md:60` says every push to `main` deploys and `workflow_dispatch` is not added. | **Yes.** | **Legacy bypass (ARCH-09).** `main` has no classic branch protection (HTTP 404) and no rulesets (empty list), observed through `gh api`. Documented intent at `constant-learning/docs/deployment.md:52` restricts the environment to protected `main`; the observed environment branch policy is null. The job `if` at `constant-learning/.github/workflows/ci-cd.yml:74` is the only ref guard. Org-level rulesets: HOLD-12. |
| Push to `main` or manual `production` dispatch, `overflow/.github/workflows/ci-cd.yml` job `deploy-production` (`:4-7` push, `:15` dispatch, `:410-412` condition, `:414` environment, `:416-417` NAMESPACE and OVERLAY, `:479` `kubectl apply -k .`) | `production`. Observed: no protection rules, `can_admins_bypass` true. | None documented in the repository. | **Yes.** | Writes the Overflow workloads into `apps-production` (section 8). F02 records the same trigger (`olympus/docs/foundation/deployment-ownership.md:37`). |
| Push to `development` or `main`, or manual dispatch, `overflow/.github/workflows/ci-cd.yml` job `terraform` (`:4-7`, `:15`, `:207-212` condition, `:215` environment, `:268-274` apply) | `production` for `main` refs, otherwise `staging` (`:215`). Observed `production`: no protection rules. | None documented. | **Yes** for `main` pushes; the apply runs `terraform apply -auto-approve tfplan` (`:274`). | Writes `apps-production` objects: the TLS copy (`overflow/terraform/main.tf:49-52`) and `overflow-infra-config` (`overflow/terraform/main.tf:174-177`). The root also contains staging and production, so a `development` run can change production objects (`olympus/docs/foundation/deployment-ownership.md:44`). Live state of this root: HOLD-15. |
| Push to `main` touching `terraform/**` or `deploy.yml`, `infrastructure-helios/.github/workflows/deploy.yml` job `apply` (`:3-8` triggers, `:145` condition, `:146-147` environment, `:183` apply) | `production`. Observed: `required_reviewers` rule present, `custom_branch_policies` true, `protected_branches` false, `can_admins_bypass` false. | Yes: required reviewers (observed, `gh api`). | **No**, assuming the reviewer rule holds. Reviewer identities: HOLD-04. | Writes the `apps-production` Namespace object only (`infrastructure-helios/terraform/namespaces.tf:32-34`). Constant Learning workloads are not in this root. The same workflow also has a manual `destroy` job (`infrastructure-helios/.github/workflows/deploy.yml:188-223`, environment `production`, same reviewer gate) that runs `terraform destroy -auto-approve` and can delete the `apps-production` Namespace. |

Compare with F02 (`olympus/docs/foundation/deployment-ownership.md:33-37`). The F02 Constant Learning row matches the observed trigger, environment and overlay. The Helios apply and Overflow rows match F02 as well. The live approval state of each `production` environment is the part F02 leaves open.

## 8. Neighboring workloads (Q7)

Declared in `apps-production` by Overflow. The base files are cited. Live occupancy is HOLD-02.

| Kind | Name | Citation |
|---|---|---|
| Deployment | `profile-svc` | `overflow/k8s/base/profile-svc/deployment.yaml:4` |
| Deployment | `stats-svc` | `overflow/k8s/base/stats-svc/deployment.yaml:11` |
| Deployment | `chat-svc` | `overflow/k8s/base/chat-svc/deployment.yaml:10` |
| Deployment | `estimation-svc` | `overflow/k8s/base/estimation-svc/deployment.yaml:12` |
| Deployment | `notification-svc` | `overflow/k8s/base/notification-svc/deployment.yaml:4` |
| Deployment | `overflow-webapp` | `overflow/k8s/base/overflow-webapp/deployment.yaml:11` |
| Deployment | `searxng` (no Ingress) | `overflow/k8s/base/searxng/deployment.yaml:13`; the production overlay includes it at `overflow/k8s/overlays/production/kustomization.yaml:24` |
| ConfigMap | `app-config`, generated by the production overlay (`behavior: create`) | `overflow/k8s/overlays/production/kustomization.yaml:52-55` |
| ConfigMap | `overflow-infra-config` | `overflow/terraform/main.tf:174-177` |
| Secret | `cloudflare-origin` (copy of the Helios source) | `overflow/terraform/main.tf:49-52` |
| Secret | `infisical-credentials` (base `infisical` component, included by the production overlay) | `overflow/k8s/base/infisical/secret.yaml:12`; `overflow/k8s/overlays/production/kustomization.yaml:20` |
| Secret | `searxng-secret` (required by the SearXNG Deployment, created by CI) | `overflow/k8s/base/searxng/deployment.yaml:5`; `overflow/.github/workflows/ci-cd.yml:454` |
| Secret | GHCR pull Secret (created by CI) | `overflow/.github/workflows/ci-cd.yml:445` |

The seven Deployments match the card list. No Overflow object is named `constant-learning`.

Alloy log collection (Helios):

- Namespace rule keeps `apps-staging|apps-production`: `infrastructure-helios/terraform/values/alloy-values.yaml:402` (inside `discovery.relabel "pod_logs"` at `:396`).
- A second rule keeps only pods whose `app` label is `overflow-webapp`: `infrastructure-helios/terraform/values/alloy-values.yaml:410`.
- Consequence observed in source: Constant Learning pods (label `app: constant-learning`, `constant-learning/k8s/base/deployment.yaml:6`) are not matched by this rule. Live Alloy configuration: HOLD-14.

## 9. Production-only route (Q8)

Ordered route, each step cited.

1. Push to `main` starts the workflow: `constant-learning/.github/workflows/ci-cd.yml:4-6`.
2. Job `build-and-push`: checkout `:31`; Docker guard for the PostgreSQL tests `:38-39`; build `:41-42`; tests `:44-45`; lowercased owner `:47-49`; Buildx `:51`; GHCR login `:54-59`; build and push with tag `$GITHUB_SHA` `:61-69`; outputs `image` and `digest` `:23-25`.
3. Job `deploy-production`: needs `build-and-push` `:73`; condition `refs/heads/main` on push `:74`; runner group `HeliosRunners` and labels `:76-77`; environment `production` `:78`; timeout `:79`; concurrency `constant-learning-production`, no cancel `:82-84`; checkout of the exact SHA `:86-90`; environment variables for `PUBLIC_HOST`, `KUBECONFIG` and the three `INFISICAL_*` names `:92-100`; run `python3 -u tools/deployment/deploy.py` `:101`.
4. `deploy.py` `settings()`: push and `main` only `constant-learning/tools/deployment/deploy.py:72-73`; 40-hex SHA and `sha256:` digest `:78`; image must equal `ghcr.io/<lowercased repository>` `:80-82`; `PUBLIC_HOST` DNS syntax `:83-84`.
5. `deploy()` `constant-learning/tools/deployment/deploy.py:176`: first GitHub `main` check, skip if stale `:178-180`; temporary directory `:181`; `prepare()` `:183`, which uses the `KUBECONFIG` secret or the runner `~/.kube/config` `:94-106`, writes the bootstrap Secret `:108-114`, substitutes the host `:116-121` and appends the digest and annotations `:122-127`; rendered-manifest check `:128-130`.
6. Read-only cluster checks: namespace `:184`; `cloudflare-origin` existence `:185`; previous Deployment `:186-188`; second `main` and run-number check under the concurrency lock `:190-192`.
7. Writes: Secret apply `:199`; manifests apply `:201`; rollout wait of 8 minutes `:203`; Deployment image check `:204-207`.
8. HTTPS health: `health(host)` `:209`; function `constant-learning/tools/deployment/deploy.py:136-151`; path `/api/telegram/health` at `:140`; success requires HTTP 200 and `status` = `healthy`.
9. Failure path: diagnostics without environment or Secret values `:211-213`; final error output `:218-226`.

The runner group that step 3 selects (`HeliosRunners`, `constant-learning/docs/deployment.md:50`) is not verified: HOLD-13.

No step targets `apps-staging`. Evidence:

- `grep -rn "apps-staging" constant-learning/.github constant-learning/tools/deployment` returned no lines (exit 1, no matches).
- The only `apps-staging` reference in the repository is `constant-learning/k8s/overlays/staging/kustomization.yaml:14`. No workflow applies that overlay; F02 records the same (`olympus/docs/foundation/deployment-ownership.md:45`).

### Findings against ARCH-09 and ARCH-13 (stop conditions for the owner)

- **ARCH-09 contradiction.** `olympus/docs/architecture-decisions.md:15` requires that the exact candidate gets explicit owner approval before any production deployment, and that the legacy main-to-production bypass be retired or gated before a live promotion. The observed route deploys to `apps-production` on every push to `main` with no approval gate (section 7). The repository documents this intent (`constant-learning/docs/deployment.md:52`, `:60`). The bypass is still open. This is a stop condition for the owner.
- **ARCH-13 status.** `olympus/docs/architecture-decisions.md:19` keeps the shared namespace during the transition only if access denial on neighboring resources is proven before live cutover. Neighbors (section 8) are live in `apps-production`. Access denial is not proven offline: HOLD-02 and HOLD-03. The dedicated-namespace fallback is not decided here.
- **ARCH-13 check passed.** No Constant Learning object was found in `apps-staging`: the repository grep is empty and no workflow applies the staging overlay. Helios declares `apps-staging` (`infrastructure-helios/terraform/namespaces.tf:9-11`). Live occupancy of `apps-staging`: HOLD-02.
- **Environment policy drift.** `constant-learning/docs/deployment.md:52` asks for an environment restricted to protected `main`. Observed: no branch policy on the environment (`deployment_branch_policy` null) and no protection on `main`.

## 10. Live holds (Q9)

Every binding that the sections above mark as unverifiable appears once. Section 12 records which holds were closed or narrowed by read-only live checks after this document was first written. Commands are read-only and run by the owner. `kubectl` commands use the Helios context.

| ID | Binding | Why not provable offline | Who can verify | Read-only command the owner runs |
|---|---|---|---|---|
| HOLD-01 | Deployment, Service, Ingress `constant-learning` and Secret `constant-learning-infisical` exist in `apps-production`; live image digest | Cluster state | Helios platform operator | `kubectl --context helios -n apps-production get deploy,svc,ing,secret -o name` |
| HOLD-02 | Live occupancy of `apps-production` by the Overflow objects in section 8, and RBAC scope (roles, bindings, service accounts) that would prove access denial on neighbors (ARCH-13) | Cluster state and RBAC | Helios platform operator | `kubectl --context helios -n apps-production get role,rolebinding,sa -o name` and `kubectl --context helios -n apps-production get deploy,cm,secret -o name` |
| HOLD-03 | Kube context and identity used by the `HeliosRunners` runner when `KUBECONFIG` is absent (section 5, repository secret lookup 404) | Runner-local kubeconfig, not in the repository | Runner operator | On the runner: `kubectl config current-context` and `kubectl --context <context> --namespace apps-production auth can-i --list` |
| HOLD-04 | Reviewer identities of the Helios `production` environment (one `User` reviewer entry observed) and whether any reviewer is the owner | Reviewer identities not in the read | Helios organization owner | `gh api repos/HeliosPersonal/infrastructure-helios/environments/production --jq '.protection_rules[] \| select(.type=="required_reviewers") \| .reviewers'` |
| HOLD-05 | Value of repository variable `PUBLIC_HOST` (name observed only) | Value not read in this card | Constant Learning admin | `gh api repos/HeliosPersonal/constant-learning/actions/variables/PUBLIC_HOST --jq .value` |
| HOLD-06 | Cloudflare public hostname for `constant-learning.devoverflow.org`: origin URL, origin server name, TLS verification, route precedence and tunnel health | Dashboard state; local ConfigMap is not effective | Cloudflare account owner | Zero Trust dashboard, read-only view; public probe: `curl -sS -o /dev/null -w '%{http_code}\n' https://constant-learning.devoverflow.org/api/telegram/health` |
| HOLD-07 | DNS record type and target for the hostname (only the public A answers were observed) | Authoritative zone not read | Cloudflare account owner | `dig +short CNAME constant-learning.devoverflow.org` and `dig +short A constant-learning.devoverflow.org` |
| HOLD-08 | Infisical: project ID value (GitHub secret `INFISICAL_PROJECT_ID`), existence of environment slug `production`, path `/app`, and the machine identity's read grant | Infisical project data; no token is used | Infisical project administrator | Infisical web UI, read-only view of project environments and machine identity grants. No command. |
| HOLD-09 | Five application keys (section 5) exist under `production` `/app`, and `TELEGRAM__WEBHOOKURL` and `TELEGRAM__MINIAPPURL` match the public host | Only the key presence can be checked, and only inside Infisical | Infisical project administrator | Infisical web UI key list for `production` `/app`, names only, no values revealed |
| HOLD-10 | Live Secret `cloudflare-origin` in `infra-production` and `apps-production`, and its certificate expiry (documented 2041-02-15) | Cluster and certificate state | Helios platform operator | `kubectl --context helios -n infra-production get secret cloudflare-origin -o name`, `kubectl --context helios -n apps-production get secret cloudflare-origin -o name`, and `kubectl --context helios -n apps-production get secret cloudflare-origin -o jsonpath='{.data.tls.crt}' \| base64 -d \| openssl x509 -noout -enddate` (public certificate only, no key read) |
| HOLD-11 | GHCR package `ghcr.io/heliospersonal/constant-learning` is Public (required by `constant-learning/docs/deployment.md:30`) | Package visibility API returned HTTP 403 (needs `read:packages`) | GitHub organization owner | `gh api /orgs/HeliosPersonal/packages/container/constant-learning --jq .visibility` with a token that has `read:packages` |
| HOLD-12 | Organization rulesets that may protect `main` of `constant-learning` (repository rulesets empty, classic protection 404 observed) | Organization-level rulesets not read | GitHub organization owner | `gh api orgs/HeliosPersonal/rulesets --jq '.[].name'` |
| HOLD-13 | `HeliosRunners` runner group allows `constant-learning` (`constant-learning/docs/deployment.md:50`) | Runner group read needs `admin:org` scope (HTTP 403 observed) | GitHub organization owner | `gh api orgs/HeliosPersonal/actions/runner-groups --jq '.runner_groups[] \| {name, selected_repositories_url}'` with `admin:org` |
| HOLD-14 | Live Alloy configuration matches `infrastructure-helios/terraform/values/alloy-values.yaml:396-412` | Live Helm release values | Helios platform operator | `helm --kube-context helios -n monitoring list -o name`, then `helm --kube-context helios -n monitoring get values <alloy-release>` |
| HOLD-15 | Helios Terraform state contains the `apps_production` namespace and the Overflow TLS copy as declared; no pending plan changes to `apps-production` | Terraform state and remote state are not read in this card | Helios and Overflow Terraform operators with Azure access | `terraform -chdir=infrastructure-helios/terraform state list` filtered for `apps_production` and `cloudflare_origin` (addresses only) |
| HOLD-16 | Live run history and run-number annotation on the Constant Learning Deployment | Actions history and cluster annotation | Platform engineer | `gh run list --repo HeliosPersonal/constant-learning --workflow ci-cd.yml --limit 5` and `kubectl --context helios -n apps-production get deploy constant-learning -o jsonpath='{.metadata.annotations}'` |

Cross-reference: IDs run from HOLD-01 to HOLD-16 with no gaps, and every ID is referenced from the sections above. HOLD-01 is in sections 3 and 5. HOLD-02 is in sections 8 and 9. HOLD-03 is in sections 5 and 9. HOLD-04 and HOLD-12 are in section 7. HOLD-05, HOLD-06 and HOLD-07 are in section 4. HOLD-08 and HOLD-09 are in section 5. HOLD-10 is in section 6. HOLD-11 and HOLD-16 are in section 3. HOLD-13 is in section 9. HOLD-14 is in section 8. HOLD-15 is in section 7.

## 11. Preservation statement

This document reconciles the accepted reports without changing them. `docs/foundation/inventory.md` (F01), `docs/foundation/deployment-ownership.md` (F02), `docs/foundation/refactoring.md` (F03) and `docs/foundation/layout.md` (F04) were not edited. The only file added by this card is `docs/foundation/topology-reconciliation.md`. The read-only checks above did not change any repository, GitHub setting, cluster or Terraform state.

## 12. Live evidence addendum (2026-12-16, read-only)

After the offline pass above, the owner confirmed that the Helios cluster is reachable from the operator machine and asked for the holds that read-only commands can settle. Only `get`, `logs`, `auth can-i`, `gh api` reads, `dig` and `curl` were run, with context `helios`, plus a read of the Terraform remote state described under HOLD-15. No Secret value was printed or recorded. For `cloudflare-origin` only the public certificate expiry date was printed. The cluster, `gh api`, `dig` and `curl` checks wrote nothing. Separately, the operator opened the documentation pull request HeliosPersonal/infrastructure-helios#7, which the owner then approved and merged. The state read used a temporary read-only Azure data role that the owner approved and the operator removed afterwards; the grant and the removal are Azure access changes, not repository, cluster or Terraform state changes. The original sections 1 to 11 are unchanged, so the table in section 10 shows the state before these checks (superseded where this section says so, for example HOLD-15 and the statement at the top that no Terraform state content was read).

### Observed

- `apps-production` holds Deployments `chat-svc`, `constant-learning`, `estimation-svc`, `notification-svc`, `overflow-webapp`, `profile-svc`, `searxng`, `stats-svc`, matching Services, and Ingresses including `constant-learning` (host `constant-learning.devoverflow.org`, TLS Secret `cloudflare-origin`).
- Secrets in `apps-production` include `cloudflare-origin`, `constant-learning-infisical`, `ghcr-pull-secret`, `ibkr-basic-auth`, `infisical-credentials`, `infisical-creds` and `searxng-secret`. ConfigMaps include `wisewizard-config-*` and `overflow-infra-config`. Names `ibkr-basic-auth`, `infisical-credentials`, `infisical-creds` and `wisewizard-config-*` are declared by no repository read in this card, so there are neighbors beyond section 8.
- The `constant-learning` Deployment runs image `ghcr.io/heliospersonal/constant-learning@sha256:cc08431b57506f004fccdf966618ee831d9f9ff9fee1fa3cd44f58a6498c718b`, container port 8888, no `serviceAccountName` (the `default` ServiceAccount). Annotations record commit `1805979c483f96b3767ae951f73bf68d81af5d5a` (equal to GitHub `main`) and run number 50.
- `apps-production` has no Role, no RoleBinding and no ServiceAccount other than `default`. Namespace-scoped access control does not exist. The cluster-level bindings are `cluster-admin` (`system:masters`), `headlamp-cluster-admin`, `headlamp-oidc-admins` (`cluster-admin`) and platform components. No identity limited to Constant Learning exists in the cluster.
- `apps-staging` contains no Constant Learning object.
- Secret `cloudflare-origin` exists in `infra-production` and `apps-production`. The `apps-production` certificate expires 2041-02-15 (`notAfter=Feb 15 15:47:00 2041 GMT`).
- The `cloudflared` log on 2026-12-15T05:15:02Z shows tunnel configuration version 14. Both `*.devoverflow.org` and `devoverflow.org`, and a dedicated rule for `constant-learning.devoverflow.org`, route to `https://ingress-nginx-controller.ingress.svc.cluster.local:443` with `originServerName` `devoverflow.org`. The last rule is `http_status:404`.
- Repository variable `PUBLIC_HOST` equals `constant-learning.devoverflow.org`. `dig +short CNAME` is empty and `dig +short A` returns 104.21.52.253 and 172.67.206.21.
- The three most recent `ci-cd.yml` runs of `constant-learning` ended with success.

### Status of the holds

| ID | Status | Basis |
|---|---|---|
| HOLD-01 | Closed | Deployment, Service, Ingress and Secret `constant-learning-infisical` exist; digest above. |
| HOLD-02 | Narrowed | Neighbors enumerated (more than section 8 lists). RBAC: none is scoped to the namespace, so access denial on neighbors cannot be shown for any identity limited to Constant Learning. |
| HOLD-03 | Closed | Over SSH (the owner supplied the access alias), read-only: the single runner `k3s-01` is the systemd service `actions.runner.HeliosPersonal.k3s-01.service`, running on the only cluster node (the control-plane node) under the owner's ordinary OS user, from that user's `actions-runner` directory. The user's `~/.kube/config` has context `default` and user `default` for the node's own API server, authenticated with a client certificate (certificate and key fields; no value was read). `kubectl auth can-i '*' '*' --all-namespaces` answers `yes`, as do `delete deployments` in `apps-staging` and `get secrets` in `kube-system`. So the identity used by `deploy.py` when the `KUBECONFIG` secret is absent (section 5) is the cluster administrator, not an identity limited to Constant Learning. The runner group serves three repositories (HOLD-13). |
| HOLD-04 | Closed | The only required reviewer of the Helios `production` environment is the operator account (type `User`), and administrators cannot bypass the rule. `prevent_self_review` is false, so the operator can approve their own deployment. |
| HOLD-05 | Closed | Value equals the documented host. |
| HOLD-06 | Closed | Origin URL, port 443 and origin server name: live `cloudflared` configuration v14. Verification at default: inferred from the absent `noTLSVerify` and `caPool`. Application health: HTTP 200 on `/api/telegram/health` through a temporary `kubectl port-forward`. Public path: from the cluster node `k3s-01`, `https://constant-learning.devoverflow.org/api/telegram/health` and `https://devoverflow.org/` both answer HTTP 200, so DNS, Cloudflare, the tunnel, the ingress and the application work end to end. Dashboard (read-only, owner's logged-in session): the zone has no custom security rules and no rate-limiting rules. The operator Mac cannot reach any `devoverflow.org` host: the TLS handshake is refused (alert `access denied`) while the same Cloudflare IP address serves `www.cloudflare.com` with HTTP 200, so the refusal depends on the requested host name and lies outside the Constant Learning configuration; a local network or device filter is the likely cause (inferred, not identified). |
| HOLD-07 | Closed | Cloudflare dashboard DNS records (read-only): `constant-learning.devoverflow.org` has type `Tunnel` with target tunnel `helios-k3s`, as do the apex, `www`, `staging` and three other hosts. The zone `devoverflow.org` is on the free plan and delegated to Cloudflare name servers. |
| HOLD-08 | Narrowed (grants observed) | Through the owner's authorized Infisical connection: project `constant-learning` exists, with one environment, slug `production`, and folders `/app` and `/infisical`. The project ID value is not recorded here. Whether `INFISICAL_PROJECT_ID` equals it is not shown. From a screenshot the owner supplied of the Infisical web UI (not independently re-read by the operator): the organization has a machine identity named `ServicesIdentity` (organization role `member`, auth method Universal Auth, delete protection enabled) with project roles `Admin` on `constant-learning`, `Admin` on `Overflow`, `Admin` on `wisewizard` and `No Access` on `jobhunter`. It has no entry for `infra-production`. Which machine identity the GitHub secret `INFISICAL_CLIENT_ID` belongs to is not shown by the screenshot. GitHub secrets cannot be read back, so the operator compared the copies in the cluster: Secrets `constant-learning-infisical`, `infisical-credentials` and `infisical-creds` in `apps-production` each hold `INFISICAL_CLIENT_ID`, `INFISICAL_CLIENT_SECRET` and `INFISICAL_PROJECT_ID`, and the three client IDs share the same first eight characters (only the prefix was read and it is not recorded here). The Infisical audit-log and usage tools are not available on this plan, so the link to `ServicesIdentity` could not be shown from the operator side. The owner then supplied a second screenshot of the Universal Auth page of `ServicesIdentity`: its client ID starts with the same eight characters, so **the Constant Learning deploy identity is the shared `ServicesIdentity`** (confirmed by the owner's screenshot, not re-read by the operator). That page also shows: access token TTL and maximum TTL 30 days, unlimited token uses, trusted IPs for access tokens and for the client secret both `0.0.0.0/0` and `::/0` (any address), lockout enabled (threshold 3, duration 5 minutes), and one client secret with no description and no expiry, used about 9,200 times. No secret fragment is recorded here. |
| HOLD-09 | Narrowed | `/app` in `production` holds six keys: `CONNECTIONSTRINGS__CONSTANT_LEARNING`, `Identity__ContentEditorTelegramUserIds__0`, `TELEGRAM__BOTTOKEN`, `TELEGRAM__MINIAPPURL`, `TELEGRAM__SECRETTOKEN` and `TELEGRAM__WEBHOOKURL`. The five keys of section 5 are present. The sixth, `Identity__ContentEditorTelegramUserIds__0`, is not named in `constant-learning/docs/deployment.md`, and its casing differs from the GitHub secret `IDENTITY__CONTENTEDITORTELEGRAMUSERIDS__0`. The names of `TELEGRAM__MINIAPPURL` and `TELEGRAM__WEBHOOKURL` were seen together with values that point to the public host from section 4; no value is recorded in this document. |
| HOLD-10 | Closed | Both Secrets exist; expiry 2041-02-15. |
| HOLD-11 | Closed | After the owner granted `read:packages`, package `ghcr.io/heliospersonal/constant-learning` reads as `public`. |
| HOLD-12 | Closed | The organization is on the Free plan; the organization rulesets API answers HTTP 403 "Upgrade to GitHub Team", so organization rulesets are not available on this plan and none can be listed or enforced. Repository-level `main` protection stays as observed in section 7. |
| HOLD-13 | Closed | After the owner granted `admin:org`, group `HeliosRunners` (visibility `selected`) lists `constant-learning`, `infrastructure-helios` and `overflow`. The group has one online runner, `k3s-01`. |
| HOLD-14 | Closed | The live ConfigMap `grafana-alloy` in `monitoring` (`config.alloy` lines 369 and 377) has the same namespace rule `apps-staging|apps-production` and the same app allowlist, `overflow-webapp` only, as `infrastructure-helios/terraform/values/alloy-values.yaml:396-412`. Helm values were not read; the rendered configuration was compared. Consequence: Constant Learning pod logs are not tailed today. |
| HOLD-15 | Narrowed | With a temporary read-only data role the owner granted and the operator removed afterwards, the remote state container `tfstate` was downloaded to a private temporary file, and only resource addresses were printed or recorded (no value). The addresses below are filtered for namespace and `cloudflare_origin` names, as the original `state list` command in this row's source would be, and are not the full contents. It holds three states: `infrastructure-helios`, `overflow` and `wisewizard`. `infrastructure-helios` contains, among others, `kubernetes_namespace.apps_production`, `kubernetes_namespace.apps_staging`, `kubernetes_secret_v1.cloudflare_origin` and `kubernetes_secret_v1.cloudflare_origin_monitoring`. `overflow` contains, among others, `kubernetes_secret_v1.cloudflare_origin_production` and `kubernetes_secret_v1.cloudflare_origin_staging`. Whether a `terraform plan` would change `apps-production` was not checked, and the presence of an address does not show that the declared attributes match the live objects. `kubernetes_secret_v1.cloudflare_origin_monitoring` is conditional in the source (`infrastructure-helios/terraform/headlamp.tf:203`), so its real address carries an index. |
| HOLD-16 | Closed | Recent runs succeeded; run-number annotation 50. |

### Infisical read and exposure

The `list-secrets` call that confirmed the key names returned the secret values as well, because the connection still had read scope after the owner reconnected it. No value was written to any file, commit, pull request or memory. The owner was told which values were exposed to the operator transcript and advised to rotate them. This is an operational note for the owner, not a repository fact; the values are not repeated here.

### Repository visibility and plan limits

Observed through `gh api` on 2026-12-16 (superseded below for `olympus`, which the owner made public later that day): `constant-learning`, `infrastructure-helios` and `overflow` are public repositories, and `olympus` is private. The organization is on the Free plan. For `olympus`, the branch protection, rulesets and rules-for-branch endpoints all answer HTTP 403 "Upgrade to GitHub Pro or make this repository public", so no branch protection or ruleset can be enabled there on this plan. For the public repositories these features should be available on the Free plan (per GitHub plan rules and the readable HTTP 200 rulesets endpoints; no write was attempted) but are not enabled (`constant-learning` `main` has no protection, section 7), so the ARCH-09 remedy for Constant Learning needs a settings change, not a plan upgrade.

### Changes made after the observation (2026-12-16)

At the owner's request and with the owner's approval, three live changes were made: two through `gh api` with the owner's account and one in the GitHub interface. They change GitHub settings, not the repository files, and were made after sections 1 to 11 and the evidence above were recorded, so those parts describe the state before them.

- `olympus` was made public by the owner (settings change in the GitHub interface). The history was scanned for token, key and password patterns before this note; only a `Password=<…>` placeholder matched.
- `constant-learning`, environment `production`: required reviewer set to the owner, administrators cannot bypass, deployment branches limited to `main`. Read back afterwards: one reviewer, `can_admins_bypass` false, one branch policy `main`.
- `constant-learning`, branch `main`: pull requests required with zero approvals, force-push and deletion forbidden, administrators not enforced. Read back afterwards.

This is the interim gate of ARCH-35 ruling 1. The legacy push-to-`main` deploy job and the shared runner kubeconfig are unchanged, so the push still starts a deploy run that now waits for the owner's approval. No cluster change was observed (the Deployment generation stayed 34).

### Third Terraform root

The remote state container also holds `wisewizard.tfstate` (6 resources, one of them `data.kubernetes_secret_v1.cloudflare_origin`). The names resemble the `wisewizard-config-*` ConfigMaps seen in `apps-production`, so this root probably manages them; that is inferred from names only. The state was inspected only for addresses, so the namespace of its resources is unknown, and the link between this root and the `wisewizard` repository in `olympus/docs/foundation/inventory.md:14` is unconfirmed. If the inference holds, it is a further neighbor of Constant Learning that section 8 does not list.

### Access update

The owner refreshed the `gh` token of the operator account with `read:packages` and `admin:org` through the device flow. Reads in this section for HOLD-04, HOLD-11, HOLD-12 and HOLD-13 were made after that and wrote nothing. The Azure state read is described under HOLD-15.

### Effect on the findings

- **Cluster scope.** The Constant Learning deploy runs as cluster administrator on the control-plane node (HOLD-03), so access denial on neighbors (ARCH-13) is not true today for any namespace. The render card must specify a ServiceAccount with a Role in `apps-production` limited to the Constant Learning objects, a kubeconfig built from its token for the deploy, and a test that the identity is denied on the neighbors and on `kube-system`.
- **Infisical scope.** The identity behind `INFISICAL_CLIENT_ID` is the shared `ServicesIdentity` (HOLD-08). It has `Admin` on `constant-learning`, `Overflow` and `wisewizard`, accepts logins from any IP address, and uses one client secret that never expires and is copied into three Secrets in `apps-production`. The Constant Learning route is therefore not limited to its own secrets, which adds to the ARCH-13 scope problem in the cluster. The render card should specify a Constant Learning identity with read access to the `constant-learning` project only, with trusted IPs limited to the runner and an expiring client secret, and a plan to rotate the shared secret.

- **ARCH-13.** No identity limited to Constant Learning exists, and the `default` ServiceAccount of `apps-production` is shared. Adopting the production Deployment in place requires a new ServiceAccount, Role and RoleBinding for Constant Learning plus a deploy credential bound to them. That is work for the render card (T2). The choice between the shared namespace and a dedicated namespace stays open until a restricted identity is shown to be denied on neighbors.
- **Port conflict.** Resolved to 443. The setup table was corrected by HeliosPersonal/infrastructure-helios#7 (merged, commit `2a5b137`); the tunnel doc was rewritten on 2026-12-19 and its open items are listed in its last section.
