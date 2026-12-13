# F02 — Deployment and Terraform ownership on Helios

Source baseline on 2026-12-12: `infrastructure-helios` at `ef6d2b4`, `constant-learning` at `c4a8f6a` and `overflow` at `efcd30a`. Paths below start at the named checkout. Repository and GitHub environment identifiers carry forward from [F01](inventory.md). Ownership here means the repository or operator path that declares or writes a resource. Effective permissions, environment protection, deployed workloads and state contents remain unverified. This review used tracked source files only.

## Terraform backend and declarations

The active roots configure Azure Blob backend `azurerm` with Entra ID authentication, resource group `rg-helios-tfstate`, account `stheliosinfrastate` and container `tfstate`.

| Owner | Configured state key | Cross-root references |
|---|---|---|
| Helios, `terraform/` | `infrastructure-helios.tfstate` (`provider.tf:7–12`) | Publishes shared namespace and service outputs (`outputs.tf:12–148`). |
| Overflow, `terraform/` | `overflow.tfstate` (`provider.tf:14–20`) | `data.terraform_remote_state.infra` reads Helios outputs from `infrastructure-helios.tfstate` (`data.tf:15–24,38–92`). One Overflow root contains both app environments. |
| Constant Learning | No tracked Terraform root or backend | The app deploys through Kubernetes manifests and its deployment script. It uses an Infisical-supplied database connection and migrates its database at startup (`docs/deployment.md:30–46`, `ConstantLearning/HostedServices/DatabaseInitializationService.cs:27`). |

These are root-module addresses derived from declarations. Where `count` is zero or one, `[0]` is the configured instance address if enabled. No state was queried.

| Root / scope | Declared addresses | Source within root |
|---|---|---|
| Helios / namespaces | `kubernetes_namespace.apps_staging` → `apps-staging`, `kubernetes_namespace.infra_production` → `infra-production`, `kubernetes_namespace.apps_production` → `apps-production`, `kubernetes_namespace.ingress` → `ingress`, `kubernetes_namespace.monitoring` → `monitoring` | `namespaces.tf:9,21,32,43,57` |
| Helios / shared runtime in `infra-production` | `helm_release.postgres`, `helm_release.rabbitmq`, `helm_release.redis`, `helm_release.keycloak` | `postgres.tf:11`, `rabbitmq.tf:11`, `redis.tf:11`, `keycloak.tf:9` |
| Helios / optional runtime in `infra-production` | `kubernetes_deployment.redis_insight[0]`, `kubernetes_persistent_volume_claim.redis_insight[0]`, `kubernetes_service.redis_insight[0]`, `kubernetes_persistent_volume_claim.ollama[0]`, `helm_release.ollama_production[0]`, `local_file.ollama_values[0]` | `redis.tf:101,190,216`, `ollama.tf:11,45,112` |
| Helios / ingress and TLS | `helm_release.ingress_nginx` in `ingress`. `kubernetes_secret_v1.cloudflare_origin`, `kubernetes_ingress_v1.keycloak_global`, `kubernetes_ingress_v1.rabbitmq`, `kubernetes_ingress_v1.redis_insight[0]` in `infra-production`. | `ingress.tf:26,57,80,137,176` |
| Helios / optional tunnel in `ingress` | `kubernetes_secret_v1.cloudflared_tunnel_token[0]`, `kubernetes_config_map_v1.cloudflared_config[0]`, `kubernetes_deployment_v1.cloudflared[0]` | `cloudflared.tf:15,35,64` |
| Helios / `monitoring` | `helm_release.kube_state_metrics`, `helm_release.node_exporter`, `kubernetes_secret.grafana_cloud_credentials`, `helm_release.grafana_alloy` | `monitoring.tf:13,52,109,129` |
| Helios / optional Headlamp in `monitoring` and cluster RBAC | `kubernetes_cluster_role.headlamp[0]`, `kubernetes_service_account.headlamp[0]`, `kubernetes_cluster_role_binding.headlamp[0]`, `kubernetes_secret.headlamp_token[0]`, `kubernetes_cluster_role_binding.headlamp_oidc_admins[0]`, `local_file.headlamp_values[0]`, `helm_release.headlamp[0]`, `kubernetes_secret_v1.cloudflare_origin_monitoring[0]`, `kubernetes_ingress_v1.headlamp[0]` | `headlamp.tf:27,51,66,90,109,133,175,203,222` |
| Overflow / shared service consumers | `data.kubernetes_secret_v1.cloudflare_origin` in `infra-production`, `null_resource.create_postgres_databases` for both environments and their shared models database | `main.tf:24,76–118`, `data.tf:49–66` |
| Overflow / namespace copies and app config | `kubernetes_secret_v1.cloudflare_origin_staging`, `kubernetes_config_map_v1.overflow_config_staging` in `apps-staging`. `kubernetes_secret_v1.cloudflare_origin_production`, `kubernetes_config_map_v1.overflow_config_production` in `apps-production`. | `main.tf:31,49,128,174`, `data.tf:38–42` |

Helios also tracks a project integration example outside the workflow's `terraform/` root. `examples/project-integration/main.tf:8–17,50,91` uses the real `overflow.tfstate` key and declares example `kubernetes_config_map_v1.app_config` and `kubernetes_ingress_v1.overflow_staging` resources for `apps-staging`. Its `data.terraform_remote_state.infra` points at the Helios key (`examples/project-integration/data.tf:7–17`). Initializing and applying it against the configured backend could affect Overflow's state. Helios documents removed Typesense declarations that may still produce deletions on the next apply (`README.md:81–94`).

## Deployment triggers and targets

| Repository | Trigger and job selection | Deployment binding |
|---|---|---|
| Helios | Push to `main` touching `terraform/**` or the deploy workflow runs plan and then apply if plan succeeds. PRs to `main` touching `terraform/**` and manual `action=plan` run plan. Manual `action=destroy` selects destroy. The plan job has no GitHub environment and includes a Terraform import and conditional force-unlock, so even PR or manual plan can change shared backend state or locking. | Self-hosted jobs restore the configured kubeconfig for the shared Helm and Kubernetes root. Apply and destroy select GitHub `production` and reach all namespaces in the root. (`.github/workflows/deploy.yml:3–24,60–86,99–126,141–183,188–223`, `terraform/provider.tf:35–42`) |
| Constant Learning | Push to `main` runs backend checks and GHCR build, then `deploy-production` uses the built digest. PRs to `main` run backend tests. The manual and branch/path-filtered load-report workflow only uploads an artifact. | `deploy-production` uses GitHub `production`, the `HeliosRunners` group and the `apps-production` overlay. The script uses the kubeconfig secret when set or the runner fallback. The `apps-staging` overlay has placeholders and no automatic deployment job. (`.github/workflows/ci-cd.yml:3–6,16–25,71–101`, `.github/workflows/backend-tests.yml:3–13`, `.github/workflows/load-report-artifact.yml:2–18`, `tools/deployment/deploy.py:16,119,184–203`, `docs/deployment.md:28,56–60`, `k8s/overlays/staging/kustomization.yaml:6–14`) |
| Overflow | `development` and `main` pushes except docs-only changes, or manual dispatch with target `staging` or `production`, run checks and image builds before Terraform and deployment. The PR trigger is commented out. Terraform can apply changes on either push branch or on any manual dispatch. The declared optional `branch` input is unused by checkout or the job conditions. | Self-hosted jobs use the runner kubeconfig. `development` pushes and manual staging dispatches select the staging overlay and `apps-staging`. `main` pushes and manual production dispatches select the production overlay and `apps-production`. Both deploy jobs depend on the same Terraform job. (`.github/workflows/ci-cd.yml:3–27,204–274,279–350,407–479`, `k8s/overlays/staging/kustomization.yaml:31`, `k8s/overlays/production/kustomization.yaml:17`) |

### Staging paths with production effects

| Path | GitHub environment and eligible target |
|---|---|
| Overflow manual dispatch with `environment=staging` from `refs/heads/main` | `terraform` selects GitHub `production` because the `main` ref satisfies its environment expression. With a successful plan showing changes, the step can apply to the shared Overflow state. The downstream app job selects `staging`; the production app job is excluded by its event predicate. |
| Overflow `development` push or manual staging dispatch from a ref other than `main` | `terraform` selects GitHub `staging` and can still apply the same root. If the plan includes changes to production TLS, the production ConfigMap or database provisioning, the full-root apply can write those changes given sufficient privileges. |
| Constant Learning use of `main` CI to build a staging candidate | Pushing to `main` through the existing pipeline queues `deploy-production` after a successful build. Applying the static staging overlay by itself has no GitHub trigger. |

Source: Overflow `.github/workflows/ci-cd.yml:204–215,249–289,407–417`, `terraform/main.tf:31–118,128–176`. Constant Learning `.github/workflows/ci-cd.yml:3–6,71–78`, `docs/deployment.md:56–60`.

## Shared services and ownership boundaries

- **Helios platform** provides the namespaces, shared PostgreSQL, RabbitMQ, Redis, Keycloak, optional Ollama and Redis Insight, NGINX ingress, origin TLS source, Cloudflare connector and telemetry stack. The Cloudflare operator configures public hostnames and origin settings in the remotely managed tunnel dashboard. Alloy's `overflow-webapp` log rule currently matches `apps-staging|apps-production`. (`infrastructure-helios/README.md:3–21`, `docs/CLOUDFLARE_TUNNEL.md:9–23,49`, `terraform/values/alloy-values.yaml:396–410`)
- **Overflow application and infrastructure** writes its workloads, ingresses, pull and app bootstrap secrets through CI. Its Terraform root writes the TLS copies and app ConfigMaps in both shared app namespaces and provisions its databases in Helios PostgreSQL, including one shared models database. Its RabbitMQ vhosts `overflow-staging` and `overflow-production` are documented as operator-provisioned resources. Its configuration consumes shared Keycloak, Alloy and Ollama endpoints and uses Infisical for app secrets. (`overflow/.github/workflows/ci-cd.yml:316–350,445–479`, `terraform/data.tf:44–87`, `terraform/README.md:12–24,84–92`, `k8s/README.md:68–82`)
- **Constant Learning application** writes its Deployment, Service, Ingress and `constant-learning-infisical` bootstrap Secret. The production Ingress depends on Helios NGINX and on Overflow's `apps-production/cloudflare-origin` copy. The app consumes its own Infisical project at `production` and `/app`, with its database binding supplied there. The documented hostname also needs Cloudflare and Telegram configuration. (`constant-learning/docs/deployment.md:30–56`, `tools/deployment/deploy.py:184–203`)

Individual accountable operators, live Azure and Kubernetes permissions, exact runner contexts, environment reviewers and effective runtime bindings remain open. No workflow was dispatched, and no integration checks against providers or the cluster were run.
